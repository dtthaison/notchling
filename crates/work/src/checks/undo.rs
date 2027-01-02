use super::approvals::Approval;
use super::config::{sha256_hex, CONFIG_PATH};
use super::gate::{on_off, timeout_word, ProjectGate};
use super::turn_end::TurnTool;
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};

pub const FILE: &str = "checks/setups.json";
pub const MAX_RECORDS: usize = 500;
pub const WAITING: &str = "waiting";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Written {
    pub sha256: String,
    pub new_folder: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Approved {
    pub set: String,
    pub hash: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub at: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GateWrote {
    pub before: ProjectGate,
    pub after: ProjectGate,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Hooked {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mark: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct Left {
    pub job: String,
    pub branch: String,
    pub folder: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Record {
    pub setup: String,
    pub project: String,
    pub at_ms: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub file: Option<Written>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub approvals: Vec<Approved>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gate: Option<GateWrote>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pending: Option<BTreeMap<String, String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hook: Option<Hooked>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub places: Vec<Left>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub undone_ms: Option<i64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum JobNow {
    Waiting,
    Running,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlaceNow {
    pub job: String,
    pub branch: String,
    pub folder: String,
    pub pull: Option<u64>,
    pub work: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Aside {
    pub path: String,
    pub sha256: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Now {
    pub file: Option<String>,
    pub asides: Vec<Aside>,
    pub tracked: Option<bool>,
    pub approvals: Vec<Approval>,
    pub gate: ProjectGate,
    pub pending: Option<BTreeMap<String, String>>,
    pub hook: Option<String>,
    pub hook_needed: bool,
    pub jobs: Vec<(String, JobNow)>,
    pub places: Vec<PlaceNow>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "part", rename_all = "snake_case")]
pub enum Part {
    Job {
        job: String,
        state: JobNow,
    },
    Branch {
        job: String,
        branch: String,
        folder: String,
    },
    Gate {
        field: &'static str,
        #[serde(skip_serializing_if = "Option::is_none")]
        tool: Option<TurnTool>,
        from: String,
        to: String,
    },
    Hook,
    Approval {
        set: String,
        hash: String,
    },
    Aside {
        path: String,
        sha256: String,
    },
    File {
        path: &'static str,
        sha256: String,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Reason {
    Changed,
    TrackedByGit,
    HasPullRequest,
    HasWork,
    Needed,
    Unread,
    FileThere,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Stay {
    #[serde(flatten)]
    pub what: Part,
    pub reason: Reason,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pull: Option<u64>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Plan {
    pub back: Vec<Part>,
    pub stays: Vec<Stay>,
}

impl Plan {
    pub fn hash(&self, setup: &str) -> String {
        let shown = json!({"setup": setup, "back": self.back, "stays": self.stays});
        sha256_hex(shown.to_string().as_bytes())
    }

    fn stay(&mut self, what: Part, reason: Reason) {
        self.stays.push(Stay {
            what,
            reason,
            pull: None,
        });
    }

    pub fn place(&mut self, place: &PlaceNow) {
        let what = Part::Branch {
            job: place.job.clone(),
            branch: place.branch.clone(),
            folder: place.folder.clone(),
        };
        match (place.pull, place.work) {
            (Some(pull), _) => self.stays.push(Stay {
                what,
                reason: Reason::HasPullRequest,
                pull: Some(pull),
            }),
            (None, true) => self.stay(what, Reason::HasWork),
            (None, false) => self.back.push(what),
        }
    }
}

fn values(gate: &ProjectGate) -> Vec<(&'static str, Option<TurnTool>, String)> {
    let mut all = vec![
        ("on", None, on_off(gate.on)),
        ("maxRetries", None, gate.retries().to_string()),
        ("onTimeout", None, timeout_word(gate.on_timeout)),
        ("warmStart", None, on_off(gate.warm)),
    ];
    all.extend(TurnTool::ALL.map(|tool| {
        let on = on_off(gate.feedback.contains(&tool));
        ("feedback", Some(tool), on)
    }));
    all
}

fn gate_parts(wrote: &GateWrote, now: &ProjectGate, plan: &mut Plan) {
    let rows = values(&wrote.before).into_iter().zip(values(&wrote.after));
    for (((field, tool, before), (_, _, after)), (_, _, now)) in rows.zip(values(now)) {
        if now == before {
            continue;
        }
        let ours = now == after;
        let part = Part::Gate {
            field,
            tool,
            from: now,
            to: before,
        };
        match ours {
            true => plan.back.push(part),
            false => plan.stay(part, Reason::Changed),
        }
    }
}

pub fn gate_back(wrote: &GateWrote, now: &ProjectGate) -> ProjectGate {
    let (before, after) = (&wrote.before, &wrote.after);
    let mut gate = now.clone();
    if now.on == after.on && before.on != after.on {
        gate.on = before.on;
        gate.turned_off = before.turned_off;
        gate.from.clone_from(&before.from);
    }
    if now.retries() == after.retries() {
        gate.max_retries = before.max_retries;
    }
    if now.on_timeout == after.on_timeout {
        gate.on_timeout = before.on_timeout;
    }
    if now.warm == after.warm {
        gate.warm = before.warm;
    }
    for tool in TurnTool::ALL {
        if now.feedback.contains(&tool) != after.feedback.contains(&tool) {
            continue;
        }
        match before.feedback.contains(&tool) {
            true => gate.feedback.insert(tool),
            false => gate.feedback.remove(&tool),
        };
    }
    gate
}

fn approval_parts(wrote: &Approved, now: &[Approval], plan: &mut Plan) {
    let part = |hash: &str| Part::Approval {
        set: wrote.set.clone(),
        hash: hash.to_string(),
    };
    let given = wrote.at.as_deref();
    let mut of_set = now.iter().filter(|a| a.set == wrote.set);
    if let Some(held) = of_set.clone().find(|a| a.hash == wrote.hash) {
        match given.is_none_or(|at| at == held.at) {
            true => plan.back.push(part(&held.hash)),
            false => return plan.stay(part(&held.hash), Reason::Changed),
        }
    }
    let newer = |a: &&Approval| a.hash != wrote.hash && given.is_some_and(|at| a.at.as_str() > at);
    if let Some(own) = of_set.find(newer) {
        plan.stay(part(&own.hash), Reason::Changed);
    }
}

fn file_part(wrote: &Written, now: &Now, plan: &mut Plan) {
    let mut asides = now.asides.iter();
    let comes_back = match now.file {
        None => asides.next(),
        Some(_) => None,
    };
    let part = |aside: &Aside| Part::Aside {
        path: aside.path.clone(),
        sha256: aside.sha256.clone(),
    };
    plan.back.extend(comes_back.map(part));
    for aside in asides {
        plan.stay(part(aside), Reason::FileThere);
    }
    let Some(sha256) = now.file.as_ref().or(comes_back.map(|a| &a.sha256)) else {
        return;
    };
    let part = Part::File {
        path: CONFIG_PATH,
        sha256: wrote.sha256.clone(),
    };
    match now.tracked {
        _ if *sha256 != wrote.sha256 => plan.stay(part, Reason::Changed),
        Some(false) => plan.back.push(part),
        Some(true) => plan.stay(part, Reason::TrackedByGit),
        None => plan.stay(part, Reason::Unread),
    }
}

pub fn plan(record: &Record, now: &Now) -> Plan {
    let mut plan = Plan::default();
    for state in [JobNow::Waiting, JobNow::Running] {
        let these = now.jobs.iter().filter(|(_, at)| *at == state);
        plan.back.extend(these.map(|(job, _)| Part::Job {
            job: job.clone(),
            state,
        }));
    }
    for place in &now.places {
        plan.place(place);
    }
    if record.pending.is_some() && record.pending == now.pending {
        plan.back.push(Part::Gate {
            field: "on",
            tool: None,
            from: WAITING.to_string(),
            to: on_off(false),
        });
    }
    if let Some(wrote) = &record.gate {
        gate_parts(wrote, &now.gate, &mut plan);
    }
    if let Some((ours, held)) = record.hook.as_ref().zip(now.hook.as_ref()) {
        match &ours.mark {
            Some(mark) if mark != held => plan.stay(Part::Hook, Reason::Changed),
            _ if now.hook_needed => plan.stay(Part::Hook, Reason::Needed),
            _ => plan.back.push(Part::Hook),
        }
    }
    for wrote in &record.approvals {
        approval_parts(wrote, &now.approvals, &mut plan);
    }
    if let Some(wrote) = &record.file {
        file_part(wrote, now, &mut plan);
    }
    plan
}

pub struct Setups {
    path: PathBuf,
    lock: Mutex<()>,
}

impl Setups {
    pub fn new(data_dir: &Path) -> Setups {
        Setups {
            path: data_dir.join(FILE),
            lock: Mutex::new(()),
        }
    }

    fn hold(&self) -> MutexGuard<'_, ()> {
        self.lock.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn load(&self) -> Result<Vec<Record>, String> {
        let bytes = match std::fs::read(&self.path) {
            Ok(bytes) => bytes,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(e) => return Err(e.to_string()),
        };
        serde_json::from_slice(&bytes)
            .map_err(|e| format!("{} does not parse, left as it is: {e}", self.path.display()))
    }

    fn write(&self, rows: &[Record]) -> Result<(), String> {
        let dir = self
            .path
            .parent()
            .ok_or_else(|| "no folder for the setups".to_string())?;
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
        let text = serde_json::to_vec_pretty(rows).map_err(|e| e.to_string())?;
        let tmp = self.path.with_extension("json.tmp");
        std::fs::write(&tmp, text).map_err(|e| e.to_string())?;
        std::fs::rename(&tmp, &self.path).map_err(|e| e.to_string())
    }

    pub fn all(&self) -> Result<Vec<Record>, String> {
        let _held = self.hold();
        self.load()
    }

    pub fn begin(&self, setup: &str, project: &str, now_ms: i64) -> Result<(), String> {
        let _held = self.hold();
        let mut rows = self.load()?;
        if rows.iter().any(|r| r.setup == setup) {
            return Ok(());
        }
        if rows.len() >= MAX_RECORDS {
            let undone = rows.iter().position(|r| r.undone_ms.is_some());
            rows.remove(undone.unwrap_or(0));
        }
        rows.push(Record {
            setup: setup.to_string(),
            project: project.to_string(),
            at_ms: now_ms,
            ..Record::default()
        });
        self.write(&rows)
    }

    pub fn change(&self, setup: &str, edit: impl FnOnce(&mut Record)) -> Result<(), String> {
        let _held = self.hold();
        let mut rows = self.load()?;
        let Some(row) = rows.iter_mut().find(|r| r.setup == setup) else {
            return Ok(());
        };
        edit(row);
        self.write(&rows)
    }

    pub fn pass_hook(&self, from: &str, needs: impl Fn(&Record) -> bool) -> Result<(), String> {
        let _held = self.hold();
        let mut rows = self.load()?;
        let heir = |r: &Record| r.setup != from && r.undone_ms.is_none() && needs(r);
        let Some(heir) = rows.iter().rposition(heir) else {
            return Ok(());
        };
        let ours = rows.iter_mut().find(|r| r.setup == from);
        let Some(hook) = ours.and_then(|r| r.hook.take()) else {
            return Ok(());
        };
        rows[heir].hook = Some(hook);
        self.write(&rows)
    }

    pub fn hook_moved(&self, was: &str, now: &str) -> Result<(), String> {
        let _held = self.hold();
        let mut rows = self.load()?;
        let mut moved = false;
        for hook in rows.iter_mut().filter_map(|r| r.hook.as_mut()) {
            if hook.mark.as_deref() == Some(was) {
                hook.mark = Some(now.to_string());
                moved = true;
            }
        }
        match moved {
            true => self.write(&rows),
            false => Ok(()),
        }
    }
}

#[cfg(test)]
#[path = "undo_tests.rs"]
mod undo_tests;
