use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::build_caps::Scope;
use super::proof::{CheckResult, ProofV1, ReviewVerdict};

pub const SET_MAX: usize = 20;
pub const LIST_MAX: usize = 50;
const SHA_MIN: usize = 7;
const SHA_MAX: usize = 40;
const NAME_MAX: usize = 40;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CaseKind {
    Bug,
    Feature,
    Docs,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReplayCase {
    pub issue: u64,
    pub title: String,
    pub kind: CaseKind,
    pub base: String,
    pub fix: String,
    #[serde(default)]
    pub fix_files: u32,
    #[serde(default)]
    pub fix_lines: u32,
    pub spec: Value,
}

impl ReplayCase {
    pub fn spec_text(&self) -> String {
        self.spec.to_string()
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReplaySet {
    pub set: String,
    pub project: String,
    pub repo: String,
    pub cases: Vec<ReplayCase>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SetError {
    Name,
    Parse,
    Empty,
    TooMany,
    Duplicate(u64),
    Sha(u64),
    Spec(u64),
    Unknown(String),
}

impl SetError {
    pub fn reason(&self) -> &'static str {
        match self {
            SetError::Name => "bad_name",
            SetError::Parse => "bad_set",
            SetError::Empty => "empty_set",
            SetError::TooMany => "too_many",
            SetError::Duplicate(_) => "duplicate",
            SetError::Sha(_) => "bad_sha",
            SetError::Spec(_) => "bad_spec",
            SetError::Unknown(_) => "no_item",
        }
    }

    pub fn text(&self) -> String {
        match self {
            SetError::Name => "A replay set name is letters, digits, - and _.".to_string(),
            SetError::Parse => "That replay set is not valid.".to_string(),
            SetError::Empty => "That replay set has no cases.".to_string(),
            SetError::TooMany => format!("A replay set holds at most {SET_MAX} cases."),
            SetError::Duplicate(n) => format!("Issue {n} is in the replay set twice."),
            SetError::Sha(n) => format!("Issue {n} needs a base and a fix commit."),
            SetError::Spec(n) => format!("Issue {n} needs a spec with a goal, a size and a kind."),
            SetError::Unknown(id) => format!("{id} is not in that replay set."),
        }
    }
}

pub fn valid_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= NAME_MAX
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

fn sha_ok(text: &str) -> bool {
    (SHA_MIN..=SHA_MAX).contains(&text.len()) && text.bytes().all(|b| b.is_ascii_hexdigit())
}

fn spec_ok(case: &ReplayCase) -> bool {
    let text = |key: &str| {
        case.spec
            .get(key)
            .and_then(Value::as_str)
            .is_some_and(|t| !t.trim().is_empty())
    };
    text("goal") && text("size") && text("kind")
}

impl ReplaySet {
    pub fn parse(text: &str) -> Result<ReplaySet, SetError> {
        let set: ReplaySet = serde_json::from_str(text).map_err(|_| SetError::Parse)?;
        if !valid_name(&set.set) || set.project.trim().is_empty() || set.repo.trim().is_empty() {
            return Err(SetError::Name);
        }
        if set.cases.is_empty() {
            return Err(SetError::Empty);
        }
        if set.cases.len() > SET_MAX {
            return Err(SetError::TooMany);
        }
        for (i, case) in set.cases.iter().enumerate() {
            if set.cases[..i].iter().any(|c| c.issue == case.issue) {
                return Err(SetError::Duplicate(case.issue));
            }
            if !sha_ok(&case.base) || !sha_ok(&case.fix) {
                return Err(SetError::Sha(case.issue));
            }
            if !spec_ok(case) {
                return Err(SetError::Spec(case.issue));
            }
        }
        Ok(set)
    }

    pub fn pick(&self, items: &[String]) -> Result<Vec<ReplayCase>, SetError> {
        if items.is_empty() {
            return Ok(self.cases.clone());
        }
        let mut out: Vec<ReplayCase> = Vec::new();
        for id in items {
            let wanted = id.trim().trim_start_matches('#');
            let found = wanted
                .parse::<u64>()
                .ok()
                .and_then(|n| self.cases.iter().find(|c| c.issue == n))
                .ok_or_else(|| SetError::Unknown(id.clone()))?;
            if !out.iter().any(|c| c.issue == found.issue) {
                out.push(found.clone());
            }
        }
        Ok(out)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Gate {
    Pass,
    Fail,
    Na,
}

impl Gate {
    pub fn holds(self) -> bool {
        self != Gate::Fail
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Gates {
    pub g2: Gate,
    pub g3: Gate,
    pub g4: Gate,
    pub g5: Gate,
    pub g6: Gate,
}

impl Gates {
    pub fn failed() -> Gates {
        Gates {
            g2: Gate::Fail,
            g3: Gate::Fail,
            g4: Gate::Fail,
            g5: Gate::Fail,
            g6: Gate::Fail,
        }
    }

    pub fn all_hold(&self) -> bool {
        [self.g2, self.g3, self.g4, self.g5, self.g6]
            .iter()
            .all(|g| g.holds())
    }
}

fn of(ok: bool) -> Gate {
    if ok {
        Gate::Pass
    } else {
        Gate::Fail
    }
}

pub fn gates_of(kind: CaseKind, proof: &ProofV1) -> Gates {
    let g2 = match (kind, &proof.repro) {
        (CaseKind::Bug, Some(r)) => {
            of(r.main.result == CheckResult::Fail && r.branch.result == CheckResult::Pass)
        }
        (CaseKind::Bug, None) => Gate::Fail,
        _ => Gate::Na,
    };
    let g3 = if proof.checks.is_empty() {
        if kind == CaseKind::Docs {
            Gate::Na
        } else {
            Gate::Fail
        }
    } else {
        of(proof.checks.iter().all(|c| c.result == CheckResult::Pass))
    };
    let g4 = of(proof.zone.result == CheckResult::Pass);
    let g5 = of(proof.scope.files > 0
        && Scope {
            files: proof.scope.files,
            lines: proof.scope.lines,
        }
        .fits());
    let g6 = of(proof.review.verdict == ReviewVerdict::Merge && !proof.review.model.is_empty());
    Gates { g2, g3, g4, g5, g6 }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CaseResult {
    pub issue: u64,
    pub title: String,
    pub kind: CaseKind,
    pub outcome: String,
    pub state: String,
    pub detail: Option<String>,
    pub gates: Gates,
    pub files: u32,
    pub lines: u32,
    pub size: String,
    pub fix_files: u32,
    pub fix_lines: u32,
    pub verdict: String,
    pub rounds: u32,
    pub units: f64,
    pub tokens: u64,
    pub blocked: Vec<String>,
    pub ms: i64,
    pub passed: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RunState {
    Running,
    Done,
    Failed,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReplayRun {
    pub id: String,
    pub set: String,
    pub project: String,
    pub organization: String,
    pub state: RunState,
    pub started_ms: i64,
    pub ended_ms: Option<i64>,
    pub total: u32,
    pub cases: Vec<CaseResult>,
    pub transport_calls: u32,
    pub reason: Option<String>,
}

impl ReplayRun {
    pub fn passed(&self) -> usize {
        self.cases.iter().filter(|c| c.passed).count()
    }

    pub fn blocked(&self) -> usize {
        self.cases.iter().map(|c| c.blocked.len()).sum()
    }

    pub fn summary(&self) -> Value {
        serde_json::json!({
            "id": self.id, "set": self.set, "project": self.project, "state": self.state,
            "startedMs": self.started_ms, "endedMs": self.ended_ms, "total": self.total,
            "done": self.cases.len(), "passed": self.passed(),
            "blocked": self.blocked(), "transportCalls": self.transport_calls,
            "reason": self.reason,
        })
    }

    pub fn full(&self) -> Value {
        let mut value = self.summary();
        value["cases"] = serde_json::to_value(&self.cases).unwrap_or(Value::Null);
        value
    }
}

pub struct ReplayStore {
    dir: PathBuf,
}

impl ReplayStore {
    pub fn new(data_dir: &Path) -> ReplayStore {
        ReplayStore {
            dir: data_dir.join("bots").join("replays"),
        }
    }

    fn file(&self, id: &str) -> Option<PathBuf> {
        let clean = !id.is_empty()
            && id.len() <= 64
            && id
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_');
        clean.then(|| self.dir.join(format!("{id}.json")))
    }

    pub fn save(&self, run: &ReplayRun) -> bool {
        let Some(path) = self.file(&run.id) else {
            return false;
        };
        let Ok(bytes) = serde_json::to_vec(run) else {
            return false;
        };
        if fs::create_dir_all(&self.dir).is_err() {
            return false;
        }
        let temp = path.with_extension("tmp");
        fs::write(&temp, bytes).is_ok() && fs::rename(&temp, &path).is_ok()
    }

    pub fn get(&self, id: &str) -> Option<ReplayRun> {
        let bytes = fs::read(self.file(id)?).ok()?;
        serde_json::from_slice(&bytes).ok()
    }

    pub fn list(&self) -> Vec<ReplayRun> {
        let Ok(entries) = fs::read_dir(&self.dir) else {
            return Vec::new();
        };
        let mut runs: Vec<ReplayRun> = entries
            .filter_map(Result::ok)
            .filter(|e| e.path().extension().is_some_and(|x| x == "json"))
            .filter_map(|e| fs::read(e.path()).ok())
            .filter_map(|b| serde_json::from_slice(&b).ok())
            .collect();
        runs.sort_by(|a, b| b.started_ms.cmp(&a.started_ms).then(b.id.cmp(&a.id)));
        runs.truncate(LIST_MAX);
        runs
    }

    pub fn running(&self) -> Option<ReplayRun> {
        self.list()
            .into_iter()
            .find(|r| r.state == RunState::Running)
    }

    pub fn close_stale(&self, now_ms: i64) {
        for mut run in self.list() {
            if run.state == RunState::Running {
                run.state = RunState::Failed;
                run.ended_ms = Some(now_ms);
                run.reason = Some("restarted".to_string());
                self.save(&run);
            }
        }
    }
}

#[cfg(test)]
#[path = "replay_tests.rs"]
mod tests;
