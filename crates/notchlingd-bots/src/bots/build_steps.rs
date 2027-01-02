use super::{Flavor, Flow, Next, CUT_RUNS_GIVEN_BACK};
use crate::bots_build_ci::{wait_ci, with_log, CiWait, LOG_UNREAD};
use crate::bots_build_gates::{scope_gate, Gate0};
use crate::bots_build_notices::Told;
use crate::bots_build_outside::{
    lasting, Lasting, CHECK_TIMEOUT, CI_TIMEOUT, STORE_UNREAD, TOO_LARGE, UNSAVED,
};
use crate::bots_build_ports::{
    BuildItem, CheckKind, CheckLock, CheckRequest, CheckResult, CheckStep, CheckTest, CheckV1,
    ChecksResult, ModelPick, PublishAction, PublishRequest, PublishResult, Short,
    StepReviewRequest, WriteCtl, WriteRequest,
};
use crate::bots_checks::LOG_KIND;
use crate::bots_checks_here::{DISK_FULL, NEEDS_PACKAGES, RUNNER_ERROR};
use crate::bots_recipe::RecipeOutcome;
use crate::bots_review_step::on_item;
use notchling_engine::bridge::net::crypto::sha256_hex;
use notchling_work::bots::build_caps::{
    checks_spent, docs_only, may_write, next_fix, FixStep, CI_FIX_ROUNDS, REVIEW_FIX_ROUNDS,
    WRITER_RUN_S,
};
use notchling_work::bots::build_state::BuildState;
use notchling_work::bots::check_job::{self, MAX_FIRST_JOB};
use notchling_work::bots::machine::{FIX_ATTEMPTS, STEP_UPS};
use notchling_work::bots::outputs::OutputQuery;
use notchling_work::bots::preflight::STUCK;
use notchling_work::bots::proof::{
    ProofCheck, ProofRepro, ProofReview, Repro, ResultV1, ReviewVerdict,
};
use notchling_work::bots::publish_text::{branch_name, check_names};
use notchling_work::bots::{Actor, Detail, ItemEvent, State, WorkItem};
use std::cell::RefCell;
use std::path::PathBuf;

pub const READY_LABEL: &str = "notchling:ready";
const CHECK_TIMEOUT_S: u64 = 900;
const FEEDBACK_MAX: usize = 2_000;

const JOB_STOPPED: &str = "The checks took longer than 900 seconds and were stopped. Make the change, or the test it adds, finish sooner.";

fn own_trouble(result: &ResultV1) -> Option<&'static str> {
    let named = |step: &CheckStep| match step.name.as_str() {
        check_job::RUNNER_ERROR | check_job::WARM_DAMAGED => Some(RUNNER_ERROR),
        check_job::DISK_FULL => Some(DISK_FULL),
        check_job::NEEDS_NETWORK => Some(NEEDS_PACKAGES),
        _ => None,
    };
    result.steps.iter().find_map(named)
}

fn unfinished(reason: &str, refused: &[String]) -> String {
    if refused.is_empty() {
        return clipped(&format!("Your last run was not kept: {reason}."));
    }
    let lines = refused.join("\n");
    clipped(&format!(
        "The change of your last run was refused:\n{lines}"
    ))
}

fn clipped(text: &str) -> String {
    text.chars().take(FEEDBACK_MAX).collect()
}

pub(crate) fn main_check(flavor: Flavor) -> CheckKind {
    match flavor {
        Flavor::Docs => CheckKind::Docs,
        Flavor::Bug | Flavor::Feature => CheckKind::Full,
    }
}

pub(crate) fn checks_for(kind: CheckKind, paths: &[String]) -> Vec<CheckKind> {
    let phone = paths.iter().any(|p| p.starts_with("apps/flutter/"));
    let mut kinds = vec![kind];
    kinds.extend(phone.then_some(CheckKind::Flutter));
    kinds
}

pub(crate) fn check_manifest(
    item: &BuildItem,
    state: &BuildState,
    attempt: u32,
    kinds: Vec<CheckKind>,
    test: Option<&CheckTest>,
) -> CheckV1 {
    let head = state.head_sha.clone().unwrap_or_default();
    let base = state
        .base_sha
        .clone()
        .unwrap_or_else(|| "origin/main".to_string());
    let identity = serde_json::json!([item.organization, item.item, head, base, attempt, kinds]);
    let digest = sha256_hex(identity.to_string().as_bytes());
    let repro = kinds.contains(&CheckKind::ReproMain) || kinds.contains(&CheckKind::ReproBranch);
    CheckV1 {
        job: digest[..MAX_FIRST_JOB].to_string(),
        sha: head,
        base,
        kinds,
        test: test.filter(|_| repro).cloned(),
        timeout_s: CHECK_TIMEOUT_S,
        lock: CheckLock {
            cargo: None,
            r#pub: None,
        },
    }
}

impl Flow {
    fn branch_of(&mut self, item: &WorkItem) -> Result<String, &'static str> {
        self.own_branch(item, branch_name(self.issue, &item.title))
    }

    fn pick_for(&self, mode: Detail) -> ModelPick {
        if mode == Detail::StepUp {
            self.picks.step_up.clone()
        } else {
            self.picks.writer.clone()
        }
    }

    pub(super) fn stuck(&self) -> Next {
        let in_building = self.item().is_some_and(|i| i.state == State::Building);
        let event = if in_building {
            ItemEvent::FixFailed {
                attempt: FIX_ATTEMPTS + STEP_UPS,
            }
        } else {
            ItemEvent::Stop
        };
        if self.apply(event) {
            if let Some(item) = self.item() {
                let wanted = self.asked(&item) == Gate0::Ready;
                if wanted && !self.cancel.is_cancelled() {
                    let _ = self.send_as(
                        State::Review,
                        Detail::Publishing,
                        PublishAction::Label {
                            number: self.issue,
                            label: STUCK.to_string(),
                        },
                    );
                }
                let why = self.waits.as_deref().and_then(lasting);
                let entry = (why == Some(Lasting::Secret))
                    .then(|| self.parts.publish.secret_found(&item.id))
                    .flatten();
                let told = match entry {
                    Some(entry) => Told::StuckOnEntry(entry),
                    None => why.map_or(Told::Stuck, Told::StuckOn),
                };
                self.parts.notices.told(&item, told);
            }
        }
        Next::Done(RecipeOutcome::Blocked)
    }

    pub(super) fn stuck_for(&mut self, reason: &str) -> Next {
        self.waits = Some(reason.to_string());
        self.save_resume();
        self.ctx.keep_reason(reason);
        self.stuck()
    }

    fn unnamed(&self, item: &WorkItem) -> Next {
        let by = Actor::by(&self.ctx.instance.bot).detail("bad_title");
        if self.apply_as(ItemEvent::Question, &by) {
            self.parts.notices.told(item, Told::BadTitle);
        }
        Next::Done(RecipeOutcome::Blocked)
    }

    fn may_publish(&mut self) -> Option<Next> {
        let stopped = Next::Done(RecipeOutcome::Failed);
        let Some(item) = self.item().filter(|i| i.state == State::Review) else {
            return Some(stopped);
        };
        if self.cancel.is_cancelled() {
            return Some(stopped);
        }
        let refused = self.g0(&item);
        if self.cancel.is_cancelled() {
            return Some(stopped);
        }
        refused
    }

    fn publish_as(&mut self, step: Detail, action: PublishAction) -> Result<PublishResult, Next> {
        if let Some(next) = self.may_publish() {
            return Err(next);
        }
        self.send_as(State::Review, step, action)
            .map_err(|reason| self.not_done(reason))
    }

    fn send_as(
        &self,
        state: State,
        step: Detail,
        action: PublishAction,
    ) -> Result<PublishResult, &'static str> {
        let request = PublishRequest {
            item: self.build_item(),
            repo: self.repo.clone(),
            state,
            attempt: self.attempt(),
            step,
            ordinal: None,
            action,
        };
        self.parts
            .publish
            .publish_while(request, &|| self.may_act())
            .map_err(|failure| failure.reason)
    }

    pub(super) fn fail_round(&mut self, failing: &str, exhausted: Option<Detail>) -> Next {
        self.fix_with(vec![failing.to_string()], "check_failed", exhausted)
    }

    fn fix_with(&mut self, feedback: Vec<String>, why: &str, exhausted: Option<Detail>) -> Next {
        self.feedback = feedback;
        let mode = match next_fix(self.bs.fix_rounds, self.bs.step_ups, self.bs.writer_runs) {
            FixStep::Fix => {
                self.bs.fix_rounds += 1;
                Detail::Fixing
            }
            FixStep::StepUp => Detail::StepUp,
            FixStep::Stuck => {
                return match exhausted {
                    Some(detail) => self.needs_you(detail),
                    None => self.stuck_for(why),
                }
            }
        };
        self.save();
        self.step(mode);
        Next::Continue
    }

    fn timed_out(&mut self, failing: String) -> Next {
        if self.bs.slow == Some(self.round) {
            return self.stuck_for(CHECK_TIMEOUT);
        }
        self.bs.slow = Some(self.round);
        self.fix_with(vec![failing], CHECK_TIMEOUT, None)
    }

    fn slow_note(&self, name: &str, log: &str) -> String {
        self.noted(&format!("{name}\nIt ran out of time."), log)
    }

    pub(super) fn write_round(&mut self, item: &WorkItem, mode: Detail) -> Next {
        let step_up = mode == Detail::StepUp;
        let spent = if step_up {
            self.bs.step_ups >= STEP_UPS
        } else {
            !may_write(self.bs.writer_runs)
        };
        if spent {
            return self.stuck_for("writer_runs");
        }
        let wanted = branch_name(self.issue, &item.title);
        if check_names(&wanted, self.issue, &item.title).is_err() {
            return self.unnamed(item);
        }
        let branch = match self.branch_of(item) {
            Ok(branch) => branch,
            Err(reason) => return self.not_done(reason),
        };
        let pick = self.pick_for(mode);
        if let Some(next) = self.gated(item, &pick) {
            return next;
        }
        if step_up {
            self.bs.step_ups += 1;
        } else {
            self.bs.writer_runs += 1;
        }
        self.writing = Some(step_up);
        if !self.save() {
            self.writing = None;
            self.save_resume();
            return self.not_done(UNSAVED);
        }
        let step = if mode == Detail::Writing {
            Detail::Writing
        } else {
            mode
        };
        let request = WriteRequest {
            item: self.build_item(),
            repo: self.repo.clone(),
            branch,
            base: self
                .bs
                .base_sha
                .clone()
                .unwrap_or_else(|| "origin/main".to_string()),
            head: self.bs.head_sha.clone(),
            spec: item.spec.clone().unwrap_or_default(),
            pick: pick.clone(),
            step,
            feedback: self.feedback.clone(),
            timeout_s: WRITER_RUN_S,
        };
        let bind = |session: &str, tool: &str, pid: Option<u32>| self.ctx.bind(session, tool, pid);
        let refused = RefCell::new(Vec::new());
        let ctl = WriteCtl {
            cancel: &self.cancel,
            bind: &bind,
            refused: &|line| refused.borrow_mut().push(line),
        };
        let run = self.parts.write.write_run(request, &ctl);
        if self.cancel.is_cancelled() {
            return Next::Done(RecipeOutcome::Failed);
        }
        self.writing = None;
        let wrote = match run {
            Ok(wrote) => wrote,
            Err(failure) => {
                return self.write_failed(step_up, failure.reason, &refused.into_inner())
            }
        };
        self.feedback.clear();
        self.bs.worktree = Some(wrote.worktree.to_string_lossy().into_owned());
        self.bs.head_sha = Some(wrote.head.clone());
        if let Some(base) = self.bs.base_sha.clone() {
            self.proof.base = base;
        }
        self.proof.head = wrote.head;
        self.proof.commits.extend(wrote.commits);
        self.proof.writer = notchling_work::bots::proof::ProofWriter {
            tool: pick.tool,
            model: pick.model,
            effort: pick.effort,
            runs: self.bs.writer_runs,
            step_up: self.bs.step_ups > 0,
        };
        if wrote.test.is_some() {
            self.test = wrote.test;
        }
        self.save();
        self.save_proof();
        let next = if self.flavor == Flavor::Bug {
            Detail::CheckingRepro
        } else {
            Detail::Checking
        };
        self.step(next);
        Next::Continue
    }

    fn write_failed(&mut self, step_up: bool, reason: &str, refused: &[String]) -> Next {
        match reason {
            "cancelled" => {
                self.give_back(step_up);
                Next::Done(RecipeOutcome::Failed)
            }
            "limit" => {
                if self.bs.limited < CUT_RUNS_GIVEN_BACK {
                    self.bs.limited += 1;
                    self.give_back(step_up);
                } else {
                    self.save();
                }
                self.park_for(Detail::Limit)
            }
            STORE_UNREAD => {
                self.give_back(step_up);
                self.not_done(STORE_UNREAD)
            }
            TOO_LARGE if self.large == Some(self.round) => self.stuck_for(TOO_LARGE),
            _ => {
                if reason == TOO_LARGE {
                    self.large = Some(self.round);
                }
                let mut feedback = self.feedback.clone();
                feedback.push(unfinished(reason, refused));
                self.fix_with(feedback, reason, None)
            }
        }
    }

    fn clone_path(&self) -> PathBuf {
        let name = self.repo.replace('/', "-").to_ascii_lowercase();
        self.parts
            .clones
            .join(&self.ctx.instance.organization)
            .join(format!("{name}.git"))
    }

    fn run_checks(
        &mut self,
        kinds: Vec<CheckKind>,
    ) -> Result<(String, notchling_work::bots::proof::ResultV1), Next> {
        loop {
            if checks_spent(self.bs.check_ms) {
                return Err(self.stuck_for("check_time_spent"));
            }
            let item = self.build_item();
            let attempt = self.attempt();
            let manifest =
                check_manifest(&item, &self.bs, attempt, kinds.clone(), self.test.as_ref());
            let request = CheckRequest {
                item,
                repo: self.repo.clone(),
                clone: self.clone_path(),
                attempt,
                manifest,
                only: None,
            };
            let checked = self.parts.checks.check_until(request, &self.cancel);
            if self.cancel.is_cancelled() {
                return Err(Next::Done(RecipeOutcome::Failed));
            }
            match checked {
                Ok(ChecksResult::Completed { node, result, .. }) => {
                    if let Some(reason) = own_trouble(&result) {
                        return Err(self.not_done(reason));
                    }
                    let ms: u64 = result.steps.iter().map(|s| s.ms).sum();
                    self.bs.check_ms = self.bs.check_ms.saturating_add(ms);
                    self.save();
                    return Ok((node, result));
                }
                Ok(ChecksResult::Lost) => {
                    self.lost += 1;
                    if self.lost > crate::bots_build_ports::LOST_CHECK_RETRIES {
                        return Err(self.park_for(Detail::NoMachine));
                    }
                }
                Ok(ChecksResult::NoMachine) => return Err(self.park_for(Detail::NoMachine)),
                Ok(ChecksResult::Short(Short::Disk)) => return Err(self.not_done(DISK_FULL)),
                Ok(ChecksResult::Short(Short::Memory)) => {
                    return Err(self.park_for(Detail::LowMemory))
                }
                Err(failure) if failure.reason == CHECK_TIMEOUT => {
                    return Err(self.timed_out(JOB_STOPPED.to_string()))
                }
                Err(failure) => return Err(self.not_done(failure.reason)),
            }
        }
    }

    fn park_for(&mut self, detail: Detail) -> Next {
        if let Some(item) = self.item() {
            let until = self.ctx.clock.now_ms() + crate::bots_build_budget::BUDGET_PARK_MS;
            self.park_until(&item, detail, until);
        }
        Next::Done(RecipeOutcome::Pass)
    }

    fn noted(&self, name: &str, log: &str) -> String {
        let query = OutputQuery {
            item: Some(self.id.clone()),
            run: Some(self.ctx.run.id.clone()),
            kinds: vec![LOG_KIND.to_string()],
            limit: 50,
            ..OutputQuery::default()
        };
        let rows = self.ctx.store.outputs(&query).unwrap_or_default();
        rows.iter()
            .filter(|row| row.name.as_deref() == Some(log))
            .max_by_key(|row| row.n)
            .and_then(|row| self.parts.outputs.read(&row.sha).ok())
            .map_or_else(
                || name.to_string(),
                |bytes| with_log(name, &String::from_utf8_lossy(&bytes)),
            )
    }

    pub(super) fn check_repro(&mut self) -> Next {
        let Some(test) = self.test.clone() else {
            return self.fail_round("repro_unclear", Some(Detail::ReproUnclear));
        };
        let _ = test;
        let (node, result) =
            match self.run_checks(vec![CheckKind::ReproMain, CheckKind::ReproBranch]) {
                Ok(done) => done,
                Err(next) => return next,
            };
        let slow = result
            .steps
            .iter()
            .find(|s| s.result == CheckResult::Timeout);
        if let Some(step) = slow {
            let failing = self.slow_note(&step.name, &step.log);
            return self.timed_out(failing);
        }
        let Some(repro) = result.repro.clone() else {
            return self.fail_round("repro_unclear", Some(Detail::ReproUnclear));
        };
        let log_of = |name: &str| {
            result
                .steps
                .iter()
                .find(|s| s.name == name)
                .map(|s| s.log.clone())
                .unwrap_or_default()
        };
        let base = self.bs.base_sha.clone().unwrap_or_default();
        let head = self.bs.head_sha.clone().unwrap_or_default();
        self.proof.repro = Some(Repro {
            main: ProofRepro {
                sha: base,
                result: repro.main,
                log: log_of("repro_main"),
            },
            branch: ProofRepro {
                sha: head,
                result: repro.branch,
                log: log_of("repro_branch"),
            },
        });
        self.proof.checks.push(ProofCheck {
            kind: CheckKind::ReproMain,
            node,
            result: if repro.main == CheckResult::Fail && repro.branch == CheckResult::Pass {
                CheckResult::Pass
            } else {
                CheckResult::Fail
            },
            ms: result.steps.iter().map(|s| s.ms).sum(),
            log: log_of("repro_branch"),
            again: Vec::new(),
            excused: Vec::new(),
            missing: Vec::new(),
            part: None,
        });
        self.save_proof();
        if repro.main != CheckResult::Fail {
            return self.fail_round("repro_unclear", Some(Detail::ReproUnclear));
        }
        if repro.branch != CheckResult::Pass {
            let failing = self.noted("repro_branch", &log_of("repro_branch"));
            return self.fail_round(&failing, None);
        }
        self.step(Detail::Checking);
        Next::Continue
    }

    pub(super) fn check_full(&mut self) -> Next {
        let worktree = PathBuf::from(self.bs.worktree.clone().unwrap_or_default());
        let base = self
            .bs
            .base_sha
            .clone()
            .unwrap_or_else(|| "origin/main".to_string());
        let head = self.bs.head_sha.clone().unwrap_or_default();
        let Ok(stat) = self.parts.diffs.stat(&worktree, &base, &head) else {
            return self.not_done("diff");
        };
        self.proof.scope = notchling_work::bots::proof::ProofScope {
            files: stat.files,
            lines: stat.lines,
        };
        if let Err(detail) = scope_gate(&stat, &self.spec) {
            self.proof.zone = notchling_work::bots::proof::ProofZone {
                result: CheckResult::Fail,
                protected: stat.protected.clone(),
            };
            self.save_proof();
            return self.needs_you(detail);
        }
        self.proof.zone = notchling_work::bots::proof::ProofZone {
            result: CheckResult::Pass,
            protected: stat.protected.clone(),
        };
        let skip = self.flavor == Flavor::Docs && docs_only(&stat.paths);
        if !skip {
            let kind = main_check(self.flavor);
            let (node, result) = match self.run_checks(checks_for(kind, &stat.paths)) {
                Ok(done) => done,
                Err(next) => return next,
            };
            let failing = result
                .steps
                .iter()
                .find(|s| matches!(s.result, CheckResult::Fail | CheckResult::Timeout));
            for earlier in &mut self.proof.checks {
                earlier.again.clear();
                earlier.excused.clear();
                earlier.part = None;
            }
            let all = |names: fn(&CheckStep) -> &Vec<String>| {
                result.steps.iter().flat_map(names).cloned().collect()
            };
            self.proof.checks.push(ProofCheck {
                kind,
                node,
                result: failing.map_or(CheckResult::Pass, |s| s.result),
                ms: result.steps.iter().map(|s| s.ms).sum(),
                log: failing
                    .or(result.steps.last())
                    .map(|s| s.log.clone())
                    .unwrap_or_default(),
                again: all(|step| &step.again),
                excused: all(|step| &step.excused),
                missing: all(|step| &step.missing),
                part: result.steps.iter().find_map(|step| step.part.clone()),
            });
            self.save_proof();
            if let Some(step) = failing {
                if step.result == CheckResult::Timeout {
                    let failing = self.slow_note(&step.name, &step.log);
                    return self.timed_out(failing);
                }
                let failing = self.noted(&step.name, &step.log);
                return self.fail_round(&failing, None);
            }
        }
        if !self.apply(ItemEvent::BuildPassed) {
            return Next::Done(RecipeOutcome::Failed);
        }
        let reviewed = self.proof.review.head == head;
        if self.bs.pr.is_some() && reviewed {
            self.step(Detail::Publishing);
        } else if self.bs.pr.is_some() || self.bs.review_rounds > 0 {
            self.step(Detail::ReReviewing);
        }
        Next::Continue
    }

    pub(super) fn reviewing(&mut self, item: &WorkItem) -> Next {
        match item.detail.as_deref().and_then(Detail::parse) {
            Some(Detail::Publishing) => self.publish_step(item),
            Some(Detail::Ci) => self.ci_step(),
            _ => self.review_step(item),
        }
    }

    fn review_step(&mut self, item: &WorkItem) -> Next {
        let worktree = PathBuf::from(self.bs.worktree.clone().unwrap_or_default());
        let base = self
            .bs
            .base_sha
            .clone()
            .unwrap_or_else(|| "origin/main".to_string());
        let head = self.bs.head_sha.clone().unwrap_or_default();
        if let Some(known) = self.reviewed.clone().filter(|r| r.head == head) {
            self.proof.review = known;
            return self.after_review();
        }
        let Ok(stat) = self.parts.diffs.stat(&worktree, &base, &head) else {
            return self.not_done("diff");
        };
        let reviewed = match self.parts.review.review_run(
            StepReviewRequest {
                item: self.build_item(),
                base,
                head: head.clone(),
                diff: stat.diff,
                spec: item.spec.clone().unwrap_or_default(),
                checks: self.proof.checks.clone(),
                writer: super::writer_of(&self.proof),
            },
            &self.cancel,
        ) {
            Ok(done) => done,
            Err(failure) => return self.review_failed(item, failure.reason),
        };
        self.succeeded();
        let changes = reviewed.verdict == ReviewVerdict::Changes;
        self.proof.review = ProofReview {
            head,
            model: reviewed.pick.model.clone(),
            verdict: reviewed.verdict,
            rounds: self.bs.review_rounds + u32::from(changes),
            findings: reviewed.findings,
        };
        if changes {
            self.feedback = reviewed.notes.iter().map(|o| clipped(o)).collect();
        }
        self.reviewed = Some(self.proof.review.clone());
        self.save_resume();
        self.after_review()
    }

    fn after_review(&mut self) -> Next {
        self.save_proof();
        if self.proof.review.verdict != ReviewVerdict::Changes {
            self.step(Detail::Publishing);
            return Next::Continue;
        }
        if self.bs.review_rounds >= REVIEW_FIX_ROUNDS {
            self.reviewed = None;
            self.save_resume();
            return self.needs_you(Detail::ReviewSplit);
        }
        self.apply(ItemEvent::ReviewChanges);
        self.bs.review_rounds += 1;
        self.save();
        Next::Continue
    }

    fn review_waits(&self) -> bool {
        let now = self.ctx.clock.now_ms();
        let item = self.build_item();
        let _job = on_item(&item.project, &item.item);
        super::review_capped(&self.ctx.store, &self.ctx.instance.project, now).unwrap_or(false)
            || self
                .parts
                .review
                .held(&super::writer_of(&self.proof))
                .is_some()
    }

    fn review_failed(&mut self, item: &WorkItem, reason: &str) -> Next {
        match reason {
            "limit" | "capped" | "no_pick" if self.review_waits() => {
                Next::Done(RecipeOutcome::Pass)
            }
            "limit" | "capped" | "no_pick" => {
                let until = self.ctx.clock.now_ms() + crate::bots_build_budget::BUDGET_PARK_MS;
                self.park_until(item, Detail::Budget, until);
                Next::Done(RecipeOutcome::Pass)
            }
            "unparsable" | "walled" => self.needs_you(Detail::ReviewSplit),
            _ => self.not_done(&format!("review_{reason}")),
        }
    }

    fn publish_step(&mut self, item: &WorkItem) -> Next {
        let head = self.bs.head_sha.clone().unwrap_or_default();
        let branch = match self.branch_of(item) {
            Ok(branch) => branch,
            Err(reason) => return self.not_done(reason),
        };
        let push = PublishAction::Push {
            clone: self.clone_path(),
            branch: branch.clone(),
            sha: head,
        };
        if let Err(next) = self.publish_as(Detail::Publishing, push) {
            return next;
        }
        let draft = PublishAction::DraftPr {
            branch,
            title: item.title.clone(),
            proof: Box::new(self.proof.clone()),
        };
        let opened = match self.publish_as(Detail::Publishing, draft) {
            Ok(opened) => opened,
            Err(next) => return next,
        };
        if self.bs.pr.is_none() {
            let Some(number) = opened.number.and_then(|n| i64::try_from(n).ok()) else {
                return self.not_done("pull_number");
            };
            self.bs.pr = Some(number);
            self.save();
        }
        self.step(Detail::Ci);
        Next::Continue
    }

    fn ci_step(&mut self) -> Next {
        let head = self.bs.head_sha.clone().unwrap_or_default();
        let wait = wait_ci(
            &*self.parts.ci,
            &self.repo,
            &head,
            &self.cancel,
            self.parts.timing.ci_poll,
            self.parts.timing.ci_limit,
        );
        match wait {
            CiWait::Green => self.finish_green(),
            CiWait::Red(names) => {
                if names.iter().any(|name| name.ends_with(LOG_UNREAD)) {
                    self.ctx.keep_reason("ci_log_unread");
                }
                if self.bs.ci_rounds >= CI_FIX_ROUNDS {
                    return self.needs_you(Detail::CiRed);
                }
                self.feedback = names;
                self.save_resume();
                self.apply(ItemEvent::ReviewChanges);
                self.bs.ci_rounds += 1;
                self.save();
                Next::Continue
            }
            CiWait::Unread(reason) => self.not_done(reason),
            CiWait::Timeout => self.not_done(CI_TIMEOUT),
            CiWait::Cancelled => Next::Done(RecipeOutcome::Failed),
        }
    }

    fn finish_green(&mut self) -> Next {
        let Some(number) = self.bs.pr.and_then(|n| u64::try_from(n).ok()) else {
            return self.not_done("pull_number");
        };
        let body = notchling_locale::bots::build_status_ready().to_string();
        let sent = [
            PublishAction::Ready { number },
            PublishAction::Label {
                number,
                label: READY_LABEL.to_string(),
            },
            PublishAction::Comment {
                number: self.issue,
                body,
            },
        ];
        for action in sent {
            if let Err(next) = self.publish_as(Detail::Ci, action) {
                return next;
            }
        }
        self.apply(ItemEvent::ReviewMerge);
        Next::Done(RecipeOutcome::Pass)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bots_build_ports::TestKind;

    #[test]
    fn a_change_asks_for_the_full_check_and_a_phone_change_for_the_phones_too() {
        let paths = |path: &str| vec!["docs/a.md".to_string(), path.to_string()];
        let asked = |flavor, path| checks_for(main_check(flavor), &paths(path));
        let of_a_crate = "crates/locale/Cargo.toml";
        assert_eq!(asked(Flavor::Bug, of_a_crate), [CheckKind::Full]);
        assert_eq!(asked(Flavor::Feature, of_a_crate), [CheckKind::Full]);
        assert_eq!(asked(Flavor::Docs, of_a_crate), [CheckKind::Docs]);
        assert_eq!(
            asked(Flavor::Feature, "apps/flutter/lib/main.dart"),
            [CheckKind::Full, CheckKind::Flutter]
        );
    }

    #[test]
    fn repro_and_full_checks_have_distinct_safe_jobs_and_valid_manifests() {
        let item = BuildItem {
            organization: "org".into(),
            project: "p".into(),
            item: "item:測".repeat(20),
            run: None,
        };
        let state = BuildState {
            head_sha: Some("a".repeat(64)),
            base_sha: Some("b".repeat(64)),
            ..BuildState::default()
        };
        let test = CheckTest {
            kind: TestKind::Cargo,
            package: "engine".into(),
            filter: "tests::regression".into(),
        };
        let repro = check_manifest(
            &item,
            &state,
            1,
            vec![CheckKind::ReproMain, CheckKind::ReproBranch],
            Some(&test),
        );
        let full = check_manifest(&item, &state, 1, vec![CheckKind::Full], Some(&test));
        assert_eq!(repro.validate_first(), Ok(()));
        assert_eq!(full.validate_first(), Ok(()));
        assert_eq!(repro.test, Some(test));
        assert_eq!(full.test, None);
        assert_ne!(repro.job, full.job);
    }
}
