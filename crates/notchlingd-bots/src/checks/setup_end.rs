use super::setup_noted::Busy;
use super::setup_parts::job_title;
use super::setup_queue::QueuedJob;
use crate::checks_fold::project_of_worktree;
use crate::checks_mistakes::short_name;
use crate::checks_ops::ChecksOps;
use notchling_engine::consent::{Consent, State as ConsentState, CHECKS_SETUP};
use notchling_engine::inbox::{Action, ActionId, Item, Kind, State, CHECKS_SETUP_ID_PREFIX};
use notchling_locale as t;
use notchling_work::bots::verify::plain;
use notchling_work::checks::setup_branch::{also_holds, branch_row, open_pulls, ready_on, Base};
use notchling_work::checks::upgrades::{branch_for, job, JobState, Row};
use serde_json::{json, Value};
use std::path::{Path, MAIN_SEPARATOR};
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

    fn line(&self, tip: Option<&Tip>) -> String {
        let said = |fallback: &str| self.error.clone().unwrap_or_else(|| fallback.to_string());
        let what = match self.state {
            "filled" | "landed" => self
                .branch
                .clone()
                .filter(|_| !tip.is_some_and(|tip| tip.jobs.contains(&self.job)))
                .unwrap_or_else(|| t::settings::checks_upgrades_filled().to_string()),
            "skipped" => said(t::inbox::checks_setup_skipped()),
            "replaced" => said(t::inbox::checks_setup_replaced()),
            "asked" => t::inbox::checks_setup_asked().to_string(),
            "declined" => t::settings::checks_upgrades_declined().to_string(),
            "unfilled" => said(t::settings::checks_upgrades_unfilled()),
            _ => said(t::settings::checks_upgrades_failed()),
        };
        let title = job(&self.job).map_or_else(|| self.job.clone(), job_title);
        let line = t::inbox::checks_setup_line(&title, &what);
        match self.error.as_ref().filter(|_| self.ready()) {
            Some(note) => format!("{line}\n{note}"),
            None => line,
        }
    }
}

struct Tip {
    branch: String,
    pull: Option<u64>,
    jobs: Vec<String>,
}

impl Tip {
    fn of(rows: &[Row], project: &str, setup: &str) -> Option<Tip> {
        let row = branch_row(rows, project, setup)?;
        Some(Tip {
            branch: row.builder.as_ref()?.branch.clone(),
            pull: row
                .pull()
                .or_else(|| open_pulls(rows, row).into_keys().next_back()),
            jobs: ready_on(rows, row).iter().map(|r| r.job.clone()).collect(),
        })
    }
}

pub(crate) struct Setup {
    consent_id: String,
    project: String,
    jobs: Vec<SetupJob>,
    tip: Option<Tip>,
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
        let mut out = json!({
            "consentId": self.consent_id,
            "project": self.project,
            "ended": self.ended(),
            "jobs": jobs,
        });
        if let Some(tip) = &self.tip {
            out["branch"] = json!(tip.branch);
            if let Some(pull) = tip.pull {
                out["pull"] = json!(pull);
            }
        }
        out
    }

    fn notice(&self, id: String, now_ms: i64) -> Item {
        let ready = self.jobs.iter().filter(|j| j.ready()).count();
        let tip = self.tip.as_ref();
        let mut lines: Vec<String> = self.jobs.iter().map(|j| j.line(tip)).collect();
        lines.extend(tip.map(|tip| t::inbox::checks_setup_branch(&tip.branch)));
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
            needs_you: Some(self.needs_user()),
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

fn named_shortly(text: &str, folder: &str, name: &str) -> String {
    let folder = folder.trim_end_matches(MAIN_SEPARATOR);
    if folder.is_empty() {
        return text.to_string();
    }
    let mut out = String::new();
    let mut rest = text;
    while let Some(at) = rest.find(folder) {
        let after = &rest[at + folder.len()..];
        let longer = after.starts_with(|c: char| c.is_alphanumeric() || matches!(c, '_' | '-'));
        out.push_str(&rest[..at]);
        out.push_str(if longer { folder } else { name });
        rest = after;
    }
    out.push_str(rest);
    out
}

fn masked_around(text: &str, branch: &str) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some(at) = rest.find(branch) {
        let mut end = at + branch.len();
        if let Some(stamp) = rest[end..].strip_prefix('-') {
            let digits = stamp.bytes().take_while(u8::is_ascii_digit).count();
            end += if digits > 0 { digits + 1 } else { 0 };
        }
        out.push_str(&crate::search_redact::mask(&rest[..at]));
        out.push_str(&rest[at..end]);
        rest = &rest[end..];
    }
    out.push_str(&crate::search_redact::mask(rest));
    out
}

struct Words<'a> {
    project: &'a str,
    home: Option<&'a Path>,
    branch: String,
}

impl Words<'_> {
    fn reason(&self, text: &str) -> Option<String> {
        let last = text.lines().rev().find(|line| !line.trim().is_empty())?;
        let mut short = named_shortly(last, self.project, short_name(self.project));
        if let Some(home) = self.home {
            short = named_shortly(&short, &home.display().to_string(), "~");
        }
        let masked = masked_around(&short, &self.branch);
        Some(plain(&masked, REASON_CHARS)).filter(|s| !s.is_empty())
    }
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

fn ran_as(job_id: &str, row: &Row, words: &Words) -> SetupJob {
    let refused = row.state == JobState::Failed && row.unread.is_none() && row.error.is_some();
    let put_aside = matches!(row.state, JobState::Asked | JobState::Declined);
    let built = row.builder.as_ref().filter(|_| !refused && !put_aside);
    let why = built.and_then(|b| b.error.as_deref());
    let error = match row.state {
        JobState::Failed => row.error.as_deref().or(why),
        JobState::Unfilled => why,
        _ => None,
    };
    SetupJob {
        over: row.state != JobState::Running && !row.to_judge(),
        ran: built.is_some(),
        branch: built.map(|b| b.branch.clone()),
        error: error.and_then(|e| words.reason(e)),
        ..SetupJob::unbuilt(job_id, row.state.as_str())
    }
}

fn unmarked_run_since(row: &Row, used_ms: Option<i64>) -> bool {
    let run = row.builder.as_ref().zip(used_ms);
    row.setup.is_none() && run.is_some_and(|(builder, used)| builder.started_ms >= used)
}

fn standing(
    card: &Consent,
    job_id: &str,
    queued: Option<&QueuedJob>,
    row: Option<&Row>,
    words: &Words,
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
            error: queued.error.as_deref().and_then(|e| words.reason(e)),
            ..SetupJob::unbuilt(job_id, state)
        };
    }
    if let Some(row) = row.filter(|r| r.setup.as_deref() == Some(card.id.as_str())) {
        return ran_as(job_id, row, words);
    }
    if let Some((state, part)) = refused_on_card(card, job_id) {
        return SetupJob {
            error: part["error"].as_str().and_then(|e| words.reason(e)),
            ..SetupJob::unbuilt(job_id, state)
        };
    }
    if card.state == ConsentState::Applying {
        return SetupJob {
            over: false,
            ..SetupJob::unbuilt(job_id, "waiting")
        };
    }
    if row.is_some_and(|r| r.alone) {
        return SetupJob {
            error: Some(t::inbox::checks_setup_alone().to_string()),
            ..SetupJob::unbuilt(job_id, "replaced")
        };
    }
    if let Some(row) = row.filter(|r| unmarked_run_since(r, card.used_ms)) {
        return SetupJob {
            ran: false,
            ..ran_as(job_id, row, words)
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
        let undone = self.upgrades.undo.undone();
        let cards: Vec<Consent> = consent
            .store()
            .all()?
            .into_iter()
            .filter(|card| allowed_setup(card) && !undone.contains(&card.id))
            .collect();
        if cards.is_empty() {
            return Ok(Vec::new());
        }
        let waiting = queue.waiting(None)?;
        let rows = store.read(None)?;
        let setup = |card: &Consent| {
            let of_card = |r: &&Row| r.setup.as_deref() == Some(card.id.as_str());
            let asked = card.change["project"].as_str()?;
            let built = rows.iter().filter(of_card).map(|r| &r.project);
            let queued = waiting.iter().filter(|q| q.consent_id == card.id);
            let held = built.chain(queued.map(|q| &q.project)).next().cloned();
            let now = held.or_else(|| project_of_worktree(asked));
            let now = now.unwrap_or_else(|| asked.to_string());
            let project = Some(now.as_str()).filter(|now| project.is_none_or(|p| p == *now))?;
            let jobs: Vec<SetupJob> = ticked(card)
                .into_iter()
                .map(|id| {
                    let queued = waiting
                        .iter()
                        .find(|q| q.job == id && q.consent_id == card.id);
                    let own = rows.iter().filter(of_card).find(|r| r.job == id);
                    let there = || rows.iter().find(|r| r.project == project && r.job == id);
                    let row = own.or_else(there);
                    let words = Words {
                        project,
                        home: self.sets.home.as_deref(),
                        branch: branch_for(id),
                    };
                    let mut job = standing(card, id, queued, row, &words);
                    if let Some(row) = row.filter(|_| job.ready()) {
                        let gone = row.base.as_ref().and_then(Base::note);
                        job.error = also_holds(&rows, row).or(gone);
                    }
                    job
                })
                .collect();
            (!jobs.is_empty()).then(|| Setup {
                consent_id: card.id.clone(),
                project: project.to_string(),
                jobs,
                tip: Tip::of(&rows, project, &card.id),
            })
        };
        Ok(cards.iter().filter_map(setup).collect())
    }

    pub(crate) fn note_setup_end(&self, consent_id: &str) {
        let Ok(setups) = self.setups(None) else {
            return;
        };
        if let Some(setup) = setups.iter().find(|s| s.consent_id == consent_id) {
            self.tell_setup(setup);
        }
    }

    pub(crate) fn note_setup_ends(&self) {
        for setup in self.setups(None).unwrap_or_default() {
            self.tell_setup(&setup);
        }
    }

    fn tell_setup(&self, setup: &Setup) {
        let Some(inbox) = self.gate.inbox.get() else {
            return;
        };
        let undoes = self.upgrades.undo.busy(&setup.project) == Some(Busy::Undo);
        if undoes || !setup.ended() {
            return;
        }
        let id = format!("{CHECKS_SETUP_ID_PREFIX}{}", setup.consent_id);
        let told = inbox.own_item(&id);
        let mut notice = setup.notice(id, (self.clock)());
        match told {
            None if !setup.jobs.iter().any(|j| j.ran) => return,
            None => {}
            Some(told) => {
                let same = told.title == notice.title
                    && told.detail == notice.detail
                    && told.needs_you == notice.needs_you;
                if told.state != State::Open || same {
                    return;
                }
                notice.created_ms = told.created_ms;
                notice.seen = told.seen;
            }
        }
        inbox.raise(notice, None);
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
