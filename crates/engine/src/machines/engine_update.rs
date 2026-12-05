use super::engine::SetupEngine;
use super::engine_plan::{
    AdminAnswer, AdminNeed, ApprovedStep, Confirmed, PlanId, PlanKind, ShownPlan,
};
use super::shell;
use super::step::{FixOutcome, StepFix, StepId};
use super::steps_node_mac::NOT_ANSWERING;
use super::update_run::Progress;
use notchling_locale as t;
use std::collections::BTreeSet;
use std::sync::{mpsc, Arc};
use std::time::{Duration, Instant};

pub(super) const SERVICE_TRIES: u32 = 10;

fn still_starting(why: &str) -> bool {
    why.contains(NOT_ANSWERING) || why.contains("the service is activating")
}

fn fail(m: impl Into<String>) -> FixOutcome {
    FixOutcome::fail(m)
}

impl SetupEngine {
    pub fn binary_failures(&self) -> BTreeSet<String> {
        self.current_machines()
            .into_iter()
            .filter(|m| {
                self.results(&m.name)
                    .get(&StepId::NODE_BINARY)
                    .is_some_and(|r| r.state.is_fail())
            })
            .map(|m| m.name)
            .collect()
    }

    pub(super) fn update_notchling_plan(&self, names: &[String]) -> Result<ShownPlan, String> {
        if names.is_empty() {
            return Err("no machine to update".into());
        }
        let mut seen = BTreeSet::new();
        let mut steps = Vec::new();
        for name in names {
            if !seen.insert(name.clone()) {
                return Err(format!("{name} is in the update twice"));
            }
            let m = self
                .machine(name)
                .ok_or(format!("no machine named {name}"))?;
            if !self
                .step_list(&m)
                .iter()
                .any(|s| s.id == StepId::NODE_BINARY)
            {
                return Err(t::cluster::update_no_notchling(name));
            }
            let step = self.find_step(&m, &StepId::NODE_BINARY)?;
            let StepFix::Run(plan) = &step.fix else {
                return Err(format!("{name} has no Notchling Fix to run"));
            };
            if plan.needs_admin {
                if let Some(why) = shell::admin_refusal(&m) {
                    return Err(format!("{name}: {why}"));
                }
            }
            steps.push(ApprovedStep {
                id: StepId::NODE_BINARY,
                title: format!("Update Notchling on {name}"),
                display: plan.display.clone(),
                waiting: false,
                needs_admin: plan.needs_admin,
            });
        }
        Ok(ShownPlan {
            id: PlanId(0),
            machine: String::new(),
            kind: PlanKind::UpdateNotchling(names.to_vec()),
            title: format!("Update Notchling on {} machine(s)", steps.len()),
            steps,
            admin: AdminNeed::None,
        })
    }

    fn failing_after_update(&self, name: &str) -> Option<(StepId, String)> {
        let Some(m) = self.machine(name) else {
            return Some((StepId::NODE_BINARY, t::cluster::update_changed().to_owned()));
        };
        let results = self.results(name);
        [StepId::NODE_BINARY, StepId::NODE_SERVICE]
            .iter()
            .find_map(|id| {
                let step = self.find_step(&m, id).ok()?;
                let why = match results.get(id) {
                    Some(r) if r.state.is_pass() => return None,
                    Some(r) => format!("{}: {}", step.title, r.state.text()),
                    None => format!("{}: not checked after the update", step.title),
                };
                Some((id.clone(), why))
            })
    }

    fn settled_after_update(&self, name: &str, deadline: Option<Instant>) -> Result<(), String> {
        let mut waited = 0;
        loop {
            match self.failing_after_update(name) {
                None => return Ok(()),
                Some((id, why)) => {
                    if id != StepId::NODE_SERVICE
                        || !still_starting(&why)
                        || waited >= SERVICE_TRIES
                    {
                        return Err(why);
                    }
                }
            }
            waited += 1;
            let mut pause = self.service_wait;
            if let Some(deadline) = deadline {
                let left = deadline.saturating_duration_since(Instant::now());
                if left.is_zero() {
                    return Err(t::cluster::update_step_timeout().into());
                }
                pause = pause.min(left);
            }
            std::thread::sleep(pause);
            if deadline.is_some_and(|deadline| Instant::now() >= deadline) {
                return Err(t::cluster::update_step_timeout().into());
            }
            self.refresh_cheap(Some(&[name.to_owned()]));
        }
    }

    pub fn run_notchling_update(
        self: &Arc<Self>,
        confirmed: Confirmed,
        limit: Duration,
        before: impl Fn(&str) -> Result<(), String> + Send + Sync + 'static,
        answer: &dyn Fn(&str) -> AdminAnswer,
        report: &dyn Fn(&str, Progress),
    ) {
        let plan = confirmed.plan();
        let PlanKind::UpdateNotchling(names) = &plan.kind else {
            return;
        };
        let before = Arc::new(before);
        for (name, shown) in names.iter().zip(&plan.steps) {
            report(name, Progress::Updating);
            let deadline = Instant::now() + limit;
            let engine = self.clone();
            let job_name = name.clone();
            let shown = shown.clone();
            let before = before.clone();
            let typed = answer(name);
            let (send, receive) = mpsc::channel();
            let started = std::thread::Builder::new()
                .name("notchling-machine-update-step".into())
                .spawn(move || {
                    let result = engine.update_machine(job_name, &shown, &*before, typed, deadline);
                    let _ = send.send(result);
                });
            let result = match started {
                Ok(_) => {
                    match receive.recv_timeout(deadline.saturating_duration_since(Instant::now())) {
                        Ok(result) => result,
                        Err(mpsc::RecvTimeoutError::Timeout) => {
                            Err(t::cluster::update_step_timeout().into())
                        }
                        Err(mpsc::RecvTimeoutError::Disconnected) => {
                            Err(t::cluster::update_interrupted().into())
                        }
                    }
                }
                Err(_) => Err(t::cluster::update_interrupted().into()),
            };
            report(
                name,
                match result {
                    Ok(()) => Progress::Done,
                    Err(reason) => Progress::Failed { reason },
                },
            );
        }
    }

    fn update_machine(
        &self,
        name: String,
        shown: &ApprovedStep,
        before: &dyn Fn(&str) -> Result<(), String>,
        typed: AdminAnswer,
        deadline: Instant,
    ) -> Result<(), String> {
        before(&name)?;
        let _claim = self
            .claims
            .as_ref()
            .map(|claims| claims.take(&name))
            .transpose()?;
        if Instant::now() >= deadline {
            return Err(t::cluster::update_step_timeout().into());
        }
        self.refresh(Some(std::slice::from_ref(&name)), true);
        before(&name)?;
        let now = self.update_notchling_plan(std::slice::from_ref(&name))?;
        if now.steps.first() != Some(shown) {
            return Err(t::cluster::update_changed().into());
        }
        let answer = if shown.needs_admin && matches!(typed, AdminAnswer::None) {
            self.update_answer(&name, shown)
        } else {
            typed
        };
        if shown.needs_admin && matches!(answer, AdminAnswer::None) {
            return Err(t::cluster::update_password_required().into());
        }
        if Instant::now() >= deadline {
            return Err(t::cluster::update_step_timeout().into());
        }
        self.apply_binary_update(&name, shown, &answer, Some(deadline))
    }

    fn update_answer(&self, name: &str, shown: &ApprovedStep) -> AdminAnswer {
        match self.machine(name) {
            Some(machine) if machine.admin() == super::registry::AdminAccess::RootSsh => {
                AdminAnswer::RootConfirmed
            }
            Some(machine) => self.answer_for(&machine, shown, &|_| AdminAnswer::None),
            None => AdminAnswer::None,
        }
    }

    fn apply_binary_update(
        &self,
        name: &str,
        shown: &ApprovedStep,
        answer: &AdminAnswer,
        deadline: Option<Instant>,
    ) -> Result<(), String> {
        let outcome = self.run_fix(name, &StepId::NODE_BINARY, answer, &shown.display);
        if !outcome.ok {
            return Err(outcome.message);
        }
        self.settled_after_update(name, deadline)
    }

    pub(super) fn update_notchling(
        &self,
        names: &[String],
        approved: &[ApprovedStep],
        ask_admin: &dyn Fn(&ApprovedStep) -> AdminAnswer,
    ) -> FixOutcome {
        if names.len() != approved.len() {
            return fail("the update needs a look; Set up again");
        }
        let mut done = 0;
        for (name, shown) in names.iter().zip(approved) {
            let mut answer = AdminAnswer::None;
            if shown.needs_admin {
                answer = match self.machine(name) {
                    Some(m) => self.answer_for(&m, shown, ask_admin),
                    None => ask_admin(shown),
                };
                if matches!(answer, AdminAnswer::None) {
                    return fail(format!(
                        "The update stopped before {name}: cancelled; {done} machine(s) updated"
                    ));
                }
            }
            if let Err(reason) = self.apply_binary_update(name, shown, &answer, None) {
                return fail(format!(
                    "{name}: {reason}; {done} machine(s) updated before it"
                ));
            }
            done += 1;
        }
        FixOutcome::ok(format!("Notchling updated on {done} machine(s)"))
    }
}
