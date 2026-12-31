use super::setup_parts::job_title;
use super::setup_queue::QueuedJob;
use crate::checks_mistakes::short_name;
use crate::checks_ops::ChecksOps;
use notchling_engine::consent::{Consent, State as ConsentState, CHECKS_SETUP};
use notchling_engine::inbox::{Action, ActionId, Item, Kind, CHECKS_SETUP_ID_PREFIX};
use notchling_locale as t;
use notchling_work::bots::verify::plain;
use notchling_work::checks::upgrades::{job, JobState, Row};
use serde_json::{json, Value};
use std::sync::Weak;

const REASON_CHARS: usize = 200;

struct SetupJob {
    job: String,
    state: &'static str,
    over: bool,
    ran: bool,
    branch: Option<String>,
    error: Option<String>,
}

impl SetupJob {
    fn unbuilt(job: &str, state: &'static str) -> SetupJob {
        SetupJob {
            job: job.to_string(),
            state,
            over: true,
            ran: false,
            branch: None,
            error: None,
        }
    }

    fn ready(&self) -> bool {
        matches!(self.state, "filled" | "landed")
    }

    fn json(&self) -> Value {
        let mut out = json!({"job": self.job, "state": self.state});
        if let Some(branch) = &self.branch {
            out["branch"] = json!(branch);
        }
        if let Some(error) = &self.error {
            out["error"] = json!(error);
        }
        out
    }

    fn line(&self) -> String {
        let said = |fallback: &str| self.error.clone().unwrap_or_else(|| fallback.to_string());
        let what = match self.state {
            "filled" | "landed" => self
                .branch
                .clone()
                .unwrap_or_else(|| t::settings::checks_upgrades_filled().to_string()),
            "skipped" => said(t::inbox::checks_setup_skipped()),
            "replaced" => t::inbox::checks_setup_replaced().to_string(),
            "asked" => t::inbox::checks_setup_asked().to_string(),
            "declined" => t::settings::checks_upgrades_declined().to_string(),
            "unfilled" => said(t::settings::checks_upgrades_unfilled()),
            _ => said(t::settings::checks_upgrades_failed()),
        };
        let title = job(&self.job).map_or_else(|| self.job.clone(), job_title);
        t::inbox::checks_setup_line(&title, &what)
    }
}

pub(crate) struct Setup {
    consent_id: String,
    project: String,
    jobs: Vec<SetupJob>,
}

impl Setup {
    fn ended(&self) -> bool {
        self.jobs.iter().all(|j| j.over)
    }

    fn needs_user(&self) -> bool {
        let mut tried = self
            .jobs
            .iter()
            .filter(|j| !matches!(j.state, "declined" | "replaced"))
            .peekable();
        let all_failed = tried.peek().is_some()
            && tried.all(|j| matches!(j.state, "failed" | "unfilled" | "skipped"));
        all_failed || self.jobs.iter().any(|j| j.state == "asked")
    }

    pub(crate) fn json(&self) -> Value {
        let jobs: Vec<Value> = self.jobs.iter().map(SetupJob::json).collect();
        json!({"consentId": self.consent_id, "ended": self.ended(), "jobs": jobs})
    }

    fn notice(&self, id: String, now_ms: i64) -> Item {
        let ready = self.jobs.iter().filter(|j| j.ready()).count();
        let mut lines: Vec<String> = self.jobs.iter().map(SetupJob::line).collect();
        lines.push(match ready {
            0 => t::inbox::checks_setup_see().to_string(),
            _ => t::inbox::checks_setup_open().to_string(),
        });
        Item {
            id,
            kind: Kind::Notice,
            title: t::inbox::checks_setup_title(
                self.jobs.len() as u64,
                short_name(&self.project),
                &ready.to_string(),
            ),
            detail: lines.join("\n"),
            created_ms: now_ms,
            actions: vec![Action {
                id: ActionId::Done,
                label: t::inbox::decided_done().to_string(),
                primary: false,
            }],
            needs_you: self.needs_user().then_some(true),
            ..Default::default()
        }
    }
}

fn allowed_setup(card: &Consent) -> bool {
    card.kind == CHECKS_SETUP && card.change["action"] == "setup_parts" && card.used_op_id.is_some()
}

fn ticked(card: &Consent) -> Vec<&str> {
    let allowed = card.parts_allowed.as_ref().and_then(Value::as_array);
    card.change["jobs"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|j| allowed.is_some_and(|list| list.contains(&j["id"])))
        .filter_map(|j| j["job"].as_str())
        .collect()
}

fn reason(text: &str) -> Option<String> {
    let last = text.lines().rev().find(|line| !line.trim().is_empty())?;
    Some(plain(&crate::search_redact::mask(last), REASON_CHARS)).filter(|s| !s.is_empty())
}

fn refused_on_card<'a>(card: &'a Consent, job_id: &str) -> Option<(&'static str, &'a Value)> {
    let parts = card.result.as_ref()?["parts"].as_array()?;
    parts
        .iter()
        .filter(|p| p["job"].as_str() == Some(job_id))
        .find_map(|p| match p["state"].as_str() {
            Some("skipped") => Some(("skipped", p)),
            Some("failed") => Some(("failed", p)),
            _ => None,
        })
}

fn standing(
    card: &Consent,
    job_id: &str,
    queued: Option<&QueuedJob>,
    row: Option<&Row>,
) -> SetupJob {
    if let Some(queued) = queued {
        let running = row.filter(|r| r.state == JobState::Running);
        let branch = running.and_then(|r| r.builder.as_ref().map(|b| b.branch.clone()));
        let state = match running {
            Some(_) => "running",
            None => "waiting",
        };
        return SetupJob {
            over: false,
            ran: branch.is_some(),
            branch,
            error: queued.error.as_deref().and_then(reason),
            ..SetupJob::unbuilt(job_id, state)
        };
    }
    if let Some(row) = row.filter(|r| r.setup.as_deref() == Some(card.id.as_str())) {
        let refused = row.state == JobState::Failed && row.unread.is_none() && row.error.is_some();
        let put_aside = matches!(row.state, JobState::Asked | JobState::Declined);
        let built = row.builder.as_ref().filter(|_| !refused && !put_aside);
        let why = built.and_then(|b| b.error.as_deref());
        let error = match row.state {
            JobState::Failed => row.error.as_deref().or(why),
            JobState::Unfilled => why,
            _ => None,
        };
        return SetupJob {
            over: row.state != JobState::Running && !row.to_judge(),
            ran: built.is_some(),
            branch: built.map(|b| b.branch.clone()),
            error: error.and_then(reason),
            ..SetupJob::unbuilt(job_id, row.state.as_str())
        };
    }
    if let Some((state, part)) = refused_on_card(card, job_id) {
        return SetupJob {
            error: part["error"].as_str().and_then(reason),
            ..SetupJob::unbuilt(job_id, state)
        };
    }
    if card.state == ConsentState::Applying {
        return SetupJob {
            over: false,
            ..SetupJob::unbuilt(job_id, "waiting")
        };
    }
    match row.and_then(|r| r.setup.as_ref()) {
        Some(_) => SetupJob::unbuilt(job_id, "replaced"),
        None => SetupJob::unbuilt(job_id, "skipped"),
    }
}

impl ChecksOps {
    pub(crate) fn setups(&self, project: Option<&str>) -> Result<Vec<Setup>, String> {
        let consent = self.upgrades.consent.get().and_then(Weak::upgrade);
        let (Some(consent), Some(store), Some(queue)) =
            (consent, &self.upgrades.jobs, &self.upgrades.setup_queue)
        else {
            return Ok(Vec::new());
        };
        let cards: Vec<Consent> = consent
            .store()
            .all()?
            .into_iter()
            .filter(allowed_setup)
            .filter(|c| project.is_none_or(|p| c.change["project"].as_str() == Some(p)))
            .collect();
        if cards.is_empty() {
            return Ok(Vec::new());
        }
        let waiting = queue.waiting(project)?;
        let rows = store.read(project)?;
        let setup = |card: &Consent| {
            let project = card.change["project"].as_str()?;
            let jobs: Vec<SetupJob> = ticked(card)
                .into_iter()
                .map(|id| {
                    let queued = waiting
                        .iter()
                        .find(|q| q.project == project && q.job == id && q.consent_id == card.id);
                    let row = rows.iter().find(|r| r.project == project && r.job == id);
                    standing(card, id, queued, row)
                })
                .collect();
            (!jobs.is_empty()).then(|| Setup {
                consent_id: card.id.clone(),
                project: project.to_string(),
                jobs,
            })
        };
        Ok(cards.iter().filter_map(setup).collect())
    }

    pub(crate) fn note_setup_end(&self, consent_id: &str) {
        let Some(inbox) = self.gate.inbox.get() else {
            return;
        };
        let id = format!("{CHECKS_SETUP_ID_PREFIX}{consent_id}");
        if inbox.own_item(&id).is_some() {
            return;
        }
        let Ok(setups) = self.setups(None) else {
            return;
        };
        let ended = setups
            .into_iter()
            .find(|s| s.consent_id == consent_id)
            .filter(|s| s.ended() && s.jobs.iter().any(|j| j.ran));
        if let Some(setup) = ended {
            inbox.raise(setup.notice(id, (self.clock)()), None);
        }
    }

    pub(crate) fn note_job_setup(&self, project: &str, job_id: &str) {
        let row = self
            .upgrades
            .jobs
            .as_ref()
            .and_then(|store| store.get(project, job_id));
        if let Some(setup) = row.and_then(|r| r.setup) {
            self.note_setup_end(&setup);
        }
    }

    pub(crate) fn claim_for_setup(&self, waited: &QueuedJob) {
        if let Some(store) = &self.upgrades.jobs {
            let _ = store.claim(&waited.project, &waited.job, &waited.consent_id);
        }
    }
}
