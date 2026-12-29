use notchling_locale as t;
use serde_json::Value;

use super::model::Load;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Approval {
    Approved,
    Changed,
    NotApproved,
    Invalid,
}

impl Approval {
    pub fn parse(text: &str) -> Approval {
        match text {
            "approved" => Approval::Approved,
            "changed" => Approval::Changed,
            "not_approved" => Approval::NotApproved,
            _ => Approval::Invalid,
        }
    }

    pub fn word(self) -> &'static str {
        match self {
            Approval::Approved => t::settings::checks_set_approved(),
            Approval::Changed => t::settings::checks_set_changed(),
            Approval::NotApproved => t::settings::checks_set_not_approved(),
            Approval::Invalid => t::settings::checks_set_invalid(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LastRun {
    pub verdict: String,
    pub at: String,
    pub ms: u64,
    pub hash: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SetRow {
    pub name: String,
    pub hash: String,
    pub approval: Approval,
    pub steps: Vec<String>,
    pub last: Option<LastRun>,
    pub error: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Doing {
    Approving,
    Running,
}

#[derive(Clone, Debug, Default)]
pub struct SetsModel {
    pub project: Option<String>,
    pub sets: Vec<SetRow>,
    pub found: bool,
    pub can_draft: bool,
    pub setup_busy: bool,
    pub setup_note: Option<String>,
    pub load: Load,
    pub busy: Option<(String, Doing)>,
    pub note: Option<String>,
}

fn step_line(step: &Value) -> String {
    let id = step["id"].as_str().unwrap_or_default();
    let run: Vec<&str> = step["run"]
        .as_array()
        .map(|a| a.iter().filter_map(Value::as_str).collect())
        .unwrap_or_default();
    format!("{id}: {}", run.join(" "))
}

fn last_of(row: &Value) -> Option<LastRun> {
    let last = row.get("lastRun")?;
    Some(LastRun {
        verdict: last["verdict"].as_str()?.to_owned(),
        at: last["at"].as_str().unwrap_or_default().to_owned(),
        ms: last["ms"].as_u64().unwrap_or_default(),
        hash: last["hash"].as_str().unwrap_or_default().to_owned(),
    })
}

pub fn parse(reply: &Value) -> Vec<SetRow> {
    reply["sets"]
        .as_array()
        .map(|sets| {
            sets.iter()
                .map(|row| SetRow {
                    name: row["name"].as_str().unwrap_or_default().to_owned(),
                    hash: row["hash"].as_str().unwrap_or_default().to_owned(),
                    approval: Approval::parse(row["state"].as_str().unwrap_or_default()),
                    steps: row["steps"]
                        .as_array()
                        .map(|s| s.iter().map(step_line).collect())
                        .unwrap_or_default(),
                    last: last_of(row),
                    error: row["error"].as_str().map(str::to_owned),
                })
                .collect()
        })
        .unwrap_or_default()
}

pub fn verdict_word(verdict: &str) -> &'static str {
    match verdict {
        "pass" => t::settings::checks_result_pass(),
        "fail" => t::settings::checks_result_fail(),
        "timeout" => t::settings::checks_result_timeout(),
        "skipped" => t::settings::checks_result_skipped(),
        _ => t::settings::checks_result_error(),
    }
}

pub fn took(ms: u64) -> String {
    let seconds = ms / 1000;
    if seconds < 60 {
        let tenths = (ms % 1000) / 100;
        t::settings::checks_took_seconds(&format!("{seconds}.{tenths}"))
    } else {
        t::settings::checks_took_minutes(&(seconds / 60).to_string(), &(seconds % 60).to_string())
    }
}

pub fn when(at: &str) -> String {
    at.replacen('T', " ", 1).chars().take(16).collect()
}

impl LastRun {
    pub fn line(&self) -> String {
        t::settings::checks_set_last_run(
            verdict_word(&self.verdict),
            &when(&self.at),
            &took(self.ms),
        )
    }

    pub fn passed(&self) -> bool {
        self.verdict == "pass"
    }
}

impl SetRow {
    pub fn can_approve(&self) -> bool {
        matches!(self.approval, Approval::Changed | Approval::NotApproved) && !self.hash.is_empty()
    }

    pub fn can_run(&self) -> bool {
        self.approval == Approval::Approved
    }

    pub fn current_last(&self) -> Option<&LastRun> {
        self.last
            .as_ref()
            .filter(|last| !self.hash.is_empty() && last.hash == self.hash)
    }

    pub fn last_line(&self) -> String {
        match (&self.last, self.current_last()) {
            (_, Some(last)) => last.line(),
            (Some(_), None) => t::settings::checks_set_last_run_earlier().to_owned(),
            (None, None) => t::settings::checks_set_never_run().to_owned(),
        }
    }
}

impl SetsModel {
    pub fn begin_load(&mut self, project: &str) {
        if self.project.as_deref() != Some(project) {
            self.sets.clear();
            self.note = None;
            self.found = false;
            self.can_draft = false;
            self.setup_busy = false;
            self.setup_note = None;
        }
        self.project = Some(project.to_owned());
        self.load = Load::Loading;
    }

    pub fn loaded(&mut self, project: &str, reply: Result<Value, String>) {
        if self.project.as_deref() != Some(project) {
            return;
        }
        match reply {
            Ok(reply) => {
                self.found = reply["found"].as_bool().unwrap_or(false);
                self.can_draft = reply["draft"]["canSetup"].as_bool().unwrap_or(false);
                self.sets = parse(&reply);
                self.load = Load::Ready;
            }
            Err(why) => self.load = Load::Failed(why),
        }
    }

    pub fn begin_setup(&mut self) -> Option<String> {
        if self.setup_busy || self.found || !self.can_draft {
            return None;
        }
        let project = self.project.clone()?;
        self.setup_busy = true;
        self.setup_note = None;
        Some(project)
    }

    pub fn setup_finished(&mut self, reply: Result<Value, String>) {
        self.setup_busy = false;
        self.setup_note = Some(match reply {
            Ok(_) => t::settings::checks_setup_opened().to_owned(),
            Err(why) => t::settings::checks_setup_failed(&why),
        });
    }

    pub fn set(&self, name: &str) -> Option<&SetRow> {
        self.sets.iter().find(|s| s.name == name)
    }

    pub fn begin(&mut self, name: &str, doing: Doing) -> Option<(String, String, String)> {
        if self.busy.is_some() {
            return None;
        }
        let project = self.project.clone()?;
        let set = self.set(name)?;
        let allowed = match doing {
            Doing::Approving => set.can_approve(),
            Doing::Running => set.can_run(),
        };
        if !allowed {
            return None;
        }
        let hash = set.hash.clone();
        self.busy = Some((name.to_owned(), doing));
        self.note = None;
        Some((project, name.to_owned(), hash))
    }

    pub fn finished(&mut self, reply: Result<Value, String>) {
        let Some((_, doing)) = self.busy.take() else {
            return;
        };
        if let Err(why) = reply {
            self.note = Some(match doing {
                Doing::Approving => t::settings::checks_set_approve_failed(&why),
                Doing::Running => t::settings::checks_set_run_failed(&why),
            });
        }
    }

    pub fn doing(&self, name: &str) -> Option<Doing> {
        self.busy
            .as_ref()
            .filter(|(n, _)| n == name)
            .map(|(_, d)| *d)
    }
}
