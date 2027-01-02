use super::files::read_bytes_under;
use super::ledger::{prints_of_run, proposal};
use super::runner::{RunResult, Verdict as RunVerdict};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Component, Path, PathBuf};
use std::sync::Mutex;

pub const DIR: &str = ".notchling/evals";
pub const EVAL_FILE: &str = "eval.json";
pub const FILE: &str = "checks/evals.json";
pub const DEFAULT_TRIALS: u32 = 5;
pub const MIN_TRIALS: u32 = 5;
pub const MAX_TRIALS: u32 = 20;
pub const KEEP_DELTA: f64 = 0.4;
pub const TOKEN_SAVING: f64 = 0.2;
pub const MAX_RUNS: usize = 200;
pub const MAX_EVALS: usize = 64;
pub const MAX_TASK: usize = 20_000;
pub const MAX_SUBJECT: usize = 256 * 1024;
pub const TRIAL_SECS: u64 = 1_800;
pub const TOOL: &str = "claude";
pub const TOKENS_PER_TRIAL: u64 = 60_000;
const MAX_EVAL_BYTES: usize = 64 * 1024;
const MAX_ID: usize = 64;
const MAX_REF: usize = 200;
const KEYS: &[&str] = &[
    "task", "start", "subject", "grade", "fakes", "network", "trials", "judge",
];
const GRADE_KEYS: &[&str] = &["set", "measure"];
const JUDGE_KEYS: &[&str] = &["tool", "model", "effort", "prompt"];
pub const JUDGE_TOOLS: &[&str] = &["codex", "agy"];
pub const DEFAULT_JUDGE: &str = "codex";
pub const MAX_SCORE: f64 = 10.0;
const AGENT_FAMILY: &[&str] = &["claude", "opus", "sonnet", "haiku", "fable"];

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Judge {
    pub tool: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effort: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prompt: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Measure {
    pub id: String,
    pub step: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EvalDef {
    pub id: String,
    pub task: String,
    pub start: String,
    pub subject: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub grade_set: Option<String>,
    pub measure: Vec<Measure>,
    pub fakes: Vec<String>,
    pub trials: u32,
    pub judged: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub judge: Option<Judge>,
    pub unknown: Vec<String>,
}

impl EvalDef {
    pub fn checked(&self) -> bool {
        self.grade_set.is_some()
    }
}

pub fn valid_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= MAX_ID
        && id
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-' || c == '_')
}

pub fn relative_path(path: &str) -> bool {
    let p = Path::new(path);
    !path.is_empty()
        && !p.is_absolute()
        && p.components().all(|c| matches!(c, Component::Normal(_)))
}

fn valid_ref(text: &str) -> bool {
    !text.is_empty()
        && text.len() <= MAX_REF
        && !text.starts_with('-')
        && text
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "._/-~^@{}".contains(c))
}

fn text_of(value: &Value, key: &str) -> Result<Option<String>, String> {
    match value.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(s)) => Ok(Some(s.trim().to_string())),
        Some(_) => Err(format!("{key} must be text")),
    }
}

pub fn valid_trials(n: u64) -> bool {
    (MIN_TRIALS as u64..=MAX_TRIALS as u64).contains(&n)
}

pub fn trials_error() -> String {
    format!("trials must be {MIN_TRIALS} to {MAX_TRIALS}")
}

pub fn eval_hash(eval: &EvalDef, body: &[u8]) -> String {
    let mut bytes = serde_json::to_vec(eval).unwrap_or_default();
    bytes.push(0x1f);
    bytes.extend_from_slice(body);
    super::config::sha256_hex(&bytes)
}

pub fn parse(id: &str, text: &str) -> Result<EvalDef, String> {
    if !valid_id(id) {
        return Err(format!(
            "{id} is not an eval id: lower-case letters, digits, - and _"
        ));
    }
    let value: Value = serde_json::from_str(text).map_err(|e| format!("eval.json: {e}"))?;
    let Some(object) = value.as_object() else {
        return Err("eval.json must be an object".to_string());
    };
    let mut unknown: Vec<String> = object
        .keys()
        .filter(|k| !KEYS.contains(&k.as_str()))
        .cloned()
        .collect();
    let task = text_of(&value, "task")?
        .filter(|t| !t.is_empty())
        .ok_or("task is required")?;
    if task.len() > MAX_TASK {
        return Err(format!("task is longer than {MAX_TASK} bytes"));
    }
    let start = text_of(&value, "start")?.unwrap_or_else(|| "HEAD".to_string());
    if !valid_ref(&start) {
        return Err(format!("start {start} is not a git ref"));
    }
    let subject = text_of(&value, "subject")?.ok_or("subject is required")?;
    if !relative_path(&subject) {
        return Err(format!(
            "subject {subject} must be a path inside the project"
        ));
    }
    if value.get("network").and_then(Value::as_bool) == Some(true) {
        return Err("evals run with the network off: network must be false".to_string());
    }
    let trials = match value.get("trials") {
        None | Some(Value::Null) => DEFAULT_TRIALS,
        Some(v) => match v.as_u64() {
            Some(n) if valid_trials(n) => n as u32,
            _ => return Err(trials_error()),
        },
    };
    let fakes = match value.get("fakes") {
        None | Some(Value::Null) => Vec::new(),
        Some(Value::Array(list)) => {
            let mut out = Vec::new();
            for item in list {
                let Some(path) = item.as_str().filter(|p| relative_path(p)) else {
                    return Err("fakes must be paths inside the project".to_string());
                };
                out.push(path.to_string());
            }
            out
        }
        Some(_) => return Err("fakes must be a list of paths".to_string()),
    };
    let grade = value.get("grade").cloned().unwrap_or(Value::Null);
    if let Some(g) = grade.as_object() {
        unknown.extend(
            g.keys()
                .filter(|k| !GRADE_KEYS.contains(&k.as_str()))
                .map(|k| format!("grade.{k}")),
        );
    } else if !grade.is_null() {
        return Err("grade must be an object".to_string());
    }
    let grade_set = text_of(&grade, "set")?.filter(|s| !s.is_empty());
    let mut measure = Vec::new();
    for item in grade
        .get("measure")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
    {
        let id = text_of(item, "id")?.unwrap_or_default();
        let step = text_of(item, "step")?.unwrap_or_default();
        if id.is_empty() || step.is_empty() {
            return Err("each measure names an id and a step of the grade set".to_string());
        }
        measure.push(Measure { id, step });
    }
    let judge = parse_judge(&value, &mut unknown)?;
    let judged = judge.is_some();
    if grade_set.is_none() && !judged {
        return Err("grade.set names the check set that decides pass or fail".to_string());
    }
    unknown.sort();
    Ok(EvalDef {
        id: id.to_string(),
        task,
        start,
        subject,
        grade_set,
        measure,
        fakes,
        trials,
        judged,
        judge,
        unknown,
    })
}

pub fn same_family(model: &str) -> bool {
    let lower = model.to_ascii_lowercase();
    AGENT_FAMILY.iter().any(|f| lower.contains(f))
}

fn parse_judge(value: &Value, unknown: &mut Vec<String>) -> Result<Option<Judge>, String> {
    let judge = match value.get("judge") {
        None | Some(Value::Null) => return Ok(None),
        Some(j) => j,
    };
    let Some(object) = judge.as_object() else {
        return Err("judge must be an object".to_string());
    };
    unknown.extend(
        object
            .keys()
            .filter(|k| !JUDGE_KEYS.contains(&k.as_str()))
            .map(|k| format!("judge.{k}")),
    );
    let tool = text_of(judge, "tool")?
        .filter(|t| !t.is_empty())
        .unwrap_or_else(|| DEFAULT_JUDGE.to_string());
    if !JUDGE_TOOLS.contains(&tool.as_str()) {
        return Err(format!(
            "judge.tool {tool} must be codex or agy: a model family other than the agent's"
        ));
    }
    let model = text_of(judge, "model")?.filter(|m| !m.is_empty());
    if model.as_deref().is_some_and(same_family) {
        return Err("judge.model must come from a model family other than the agent's".to_string());
    }
    let effort = text_of(judge, "effort")?.filter(|e| !e.is_empty());
    let prompt = text_of(judge, "prompt")?.filter(|p| !p.is_empty());
    if prompt.as_ref().is_some_and(|p| p.len() > MAX_TASK) {
        return Err(format!("judge.prompt is longer than {MAX_TASK} bytes"));
    }
    Ok(Some(Judge {
        tool,
        model,
        effort,
        prompt,
    }))
}

pub fn judge_brief(eval: &EvalDef) -> String {
    let mut brief = format!(
        "Read the files in this folder. An agent was given the task below and its changes are here. \
Do not change any file. Score how well the task is done from 0 to {MAX_SCORE}, \
and end your reply with one line: Score: <number>.\n\nTask:\n{}\n",
        eval.task
    );
    if let Some(criteria) = eval.judge.as_ref().and_then(|j| j.prompt.as_deref()) {
        brief.push_str(&format!("\nScore it on this:\n{criteria}\n"));
    }
    brief
}

pub fn score_of(reply: &str) -> Option<f64> {
    reply.lines().rev().find_map(|line| {
        let lower = line
            .trim()
            .trim_start_matches(|c: char| !c.is_alphanumeric())
            .to_ascii_lowercase();
        let rest = lower.strip_prefix("score")?;
        let rest = rest.trim_start_matches(|c: char| c == ':' || c == '*' || c.is_whitespace());
        let number: String = rest
            .chars()
            .take_while(|c| c.is_ascii_digit() || *c == '.')
            .collect();
        let n: f64 = number.trim_end_matches('.').parse().ok()?;
        (0.0..=MAX_SCORE).contains(&n).then_some(n)
    })
}

pub fn judge_args(
    judge: &Judge,
    model: &str,
    effort: &str,
    folder: &Path,
    prompt_file: &Path,
    reason: &str,
) -> Vec<String> {
    let mut args = vec![judge.tool.clone()];
    if !model.is_empty() {
        args.extend(["--model".to_string(), model.to_string()]);
    }
    if !effort.is_empty() {
        args.extend(["--effort".to_string(), effort.to_string()]);
    }
    args.extend([
        "--json".to_string(),
        "--folder".to_string(),
        folder.display().to_string(),
        "--reason".to_string(),
        reason.to_string(),
        "--prompt-file".to_string(),
        prompt_file.display().to_string(),
        "--timeout".to_string(),
        TRIAL_SECS.to_string(),
    ]);
    args
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Found {
    pub id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub eval: Option<EvalDef>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

pub fn discover(root: &Path) -> Vec<Found> {
    let Ok(entries) = std::fs::read_dir(root.join(DIR)) else {
        return Vec::new();
    };
    let mut ids: Vec<String> = entries
        .flatten()
        .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
        .filter_map(|e| e.file_name().into_string().ok())
        .collect();
    ids.sort();
    ids.truncate(MAX_EVALS);
    ids.into_iter()
        .filter_map(|id| {
            let rel = format!("{DIR}/{id}/{EVAL_FILE}");
            let bytes = read_bytes_under(root, &rel, MAX_EVAL_BYTES)?;
            let text = String::from_utf8_lossy(&bytes);
            Some(match parse(&id, &text) {
                Ok(eval) => Found {
                    id,
                    eval: Some(eval),
                    error: None,
                },
                Err(e) => Found {
                    id,
                    eval: None,
                    error: Some(e),
                },
            })
        })
        .collect()
}

pub fn find(root: &Path, id: &str) -> Result<EvalDef, String> {
    if !valid_id(id) {
        return Err(format!("{id} is not an eval id"));
    }
    let rel = format!("{DIR}/{id}/{EVAL_FILE}");
    let bytes = read_bytes_under(root, &rel, MAX_EVAL_BYTES)
        .ok_or_else(|| format!("no eval {id}: {rel} is missing"))?;
    parse(id, &String::from_utf8_lossy(&bytes))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Arm {
    With,
    Without,
}

impl Arm {
    pub const BOTH: [Arm; 2] = [Arm::With, Arm::Without];

    pub fn as_str(self) -> &'static str {
        match self {
            Arm::With => "with",
            Arm::Without => "without",
        }
    }
}

pub fn read_subject(root: &Path, subject: &str) -> Result<Vec<u8>, String> {
    read_bytes_under(root, subject, MAX_SUBJECT)
        .ok_or_else(|| format!("the subject {subject} is missing or larger than 256 KB"))
}

fn is_link(path: &Path) -> bool {
    std::fs::symlink_metadata(path).is_ok_and(|m| m.file_type().is_symlink())
}

pub fn no_symlink(base: &Path, rel: &str) -> Result<(), String> {
    let mut walked = base.to_path_buf();
    for part in Path::new(rel).components() {
        walked.push(part);
        if is_link(&walked) {
            return Err(format!("{rel} goes through a symlink"));
        }
    }
    Ok(())
}

pub const RULE_FILES: &[&str] = &[
    "CLAUDE.md",
    "CLAUDE.local.md",
    ".claude/CLAUDE.md",
    ".claude/rules",
];

pub fn ancestor_rules(folder: &Path) -> Vec<PathBuf> {
    let mut dirs: Vec<PathBuf> = folder.ancestors().skip(1).map(Path::to_path_buf).collect();
    if let Some(real) = folder.parent().and_then(|p| std::fs::canonicalize(p).ok()) {
        dirs.extend(real.ancestors().map(Path::to_path_buf));
    }
    let mut seen = BTreeSet::new();
    dirs.into_iter()
        .filter(|dir| seen.insert(dir.clone()))
        .flat_map(|dir| RULE_FILES.iter().map(move |f| dir.join(f)))
        .filter(|p| std::fs::symlink_metadata(p).is_ok())
        .collect()
}

fn copy_fake(src: &Path, dest: &Path, depth: usize) -> Result<(), String> {
    let meta = std::fs::symlink_metadata(src).map_err(|e| e.to_string())?;
    if meta.file_type().is_symlink() || depth > 16 {
        return Ok(());
    }
    if meta.is_dir() {
        std::fs::create_dir_all(dest).map_err(|e| e.to_string())?;
        for entry in std::fs::read_dir(src).map_err(|e| e.to_string())? {
            let entry = entry.map_err(|e| e.to_string())?;
            copy_fake(&entry.path(), &dest.join(entry.file_name()), depth + 1)?;
        }
        return Ok(());
    }
    if is_link(dest) {
        return Err(format!("{} is a symlink", dest.display()));
    }
    std::fs::copy(src, dest)
        .map(|_| ())
        .map_err(|e| e.to_string())
}

pub fn lay_fakes(root: &Path, worktree: &Path, fakes: &[String]) -> Result<(), String> {
    for fake in fakes {
        if !relative_path(fake) {
            return Err(format!("fake {fake} must be a path inside the project"));
        }
        no_symlink(root, fake).map_err(|e| format!("fake {e}"))?;
        no_symlink(worktree, fake).map_err(|e| format!("fake {e}"))?;
        let src = root.join(fake);
        if std::fs::symlink_metadata(&src).is_err() {
            return Err(format!("the fake {fake} is missing"));
        }
        let dest = worktree.join(fake);
        if let Some(parent) = dest.parent() {
            std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        copy_fake(&src, &dest, 0)?;
    }
    Ok(())
}

pub fn prepare(worktree: &Path, arm: Arm, subject: &str, body: &[u8]) -> Result<(), String> {
    if !relative_path(subject) {
        return Err(format!(
            "subject {subject} must be a path inside the project"
        ));
    }
    no_symlink(worktree, subject)?;
    let path = worktree.join(subject);
    match arm {
        Arm::With => {
            if let Some(parent) = path.parent() {
                std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
            }
            std::fs::write(&path, body).map_err(|e| e.to_string())
        }
        Arm::Without => match std::fs::remove_file(&path) {
            Ok(()) => Ok(()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(e) => Err(e.to_string()),
        },
    }
}

pub fn trial_args(
    model: &str,
    effort: &str,
    folder: &Path,
    prompt_file: &Path,
    reason: &str,
) -> Vec<String> {
    let mut args = vec![TOOL.to_string(), "--model".to_string(), model.to_string()];
    if !effort.is_empty() {
        args.extend(["--effort".to_string(), effort.to_string()]);
    }
    args.extend([
        "--account".to_string(),
        "auto".to_string(),
        "--write".to_string(),
        "--clean".to_string(),
        "--no-checks".to_string(),
        "--json".to_string(),
        "--folder".to_string(),
        folder.display().to_string(),
        "--reason".to_string(),
        reason.to_string(),
        "--prompt-file".to_string(),
        prompt_file.display().to_string(),
        "--timeout".to_string(),
        TRIAL_SECS.to_string(),
    ]);
    args
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct Graded {
    pub pass: bool,
    pub prints: Vec<String>,
    pub measures: BTreeMap<String, i64>,
}

fn last_number(text: &str) -> Option<i64> {
    text.split(|c: char| !(c.is_ascii_digit() || c == '-'))
        .filter(|w| !w.is_empty() && w != &"-")
        .filter_map(|w| w.parse::<i64>().ok())
        .next_back()
}

pub fn grade(result: &RunResult, measures: &[Measure]) -> Graded {
    let pass = result.verdict == RunVerdict::Pass;
    let prints: Vec<String> = if pass {
        Vec::new()
    } else {
        prints_of_run(result)
            .into_iter()
            .map(|(print, _)| print.key)
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect()
    };
    let measures = measures
        .iter()
        .filter_map(|m| {
            let step = result.steps.iter().find(|s| s.id == m.step)?;
            Some((m.id.clone(), last_number(&step.output)?))
        })
        .collect();
    Graded {
        pass,
        prints,
        measures,
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct Trial {
    pub arm: Option<Arm>,
    pub n: u32,
    pub pass: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tokens: Option<u64>,
    pub secs: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tool_calls: Option<u64>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub prints: Vec<String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub measures: BTreeMap<String, i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub judge_tokens: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub score: Option<f64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct Tally {
    pub trials: u32,
    pub pass: u32,
    pub tokens: u64,
    pub secs: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tool_calls: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub score: Option<f64>,
}

impl Tally {
    pub fn rate(&self) -> f64 {
        if self.trials == 0 {
            0.0
        } else {
            self.pass as f64 / self.trials as f64
        }
    }
}

pub fn tally(trials: &[Trial], arm: Arm) -> Tally {
    let mine: Vec<&Trial> = trials.iter().filter(|t| t.arm == Some(arm)).collect();
    let calls: Vec<u64> = mine.iter().filter_map(|t| t.tool_calls).collect();
    let scores: Vec<f64> = mine.iter().filter_map(|t| t.score).collect();
    let score = (!scores.is_empty())
        .then(|| (scores.iter().sum::<f64>() / scores.len() as f64 * 10.0).round() / 10.0);
    Tally {
        trials: mine.len() as u32,
        pass: mine.iter().filter(|t| t.pass).count() as u32,
        tokens: mine.iter().filter_map(|t| t.tokens).sum(),
        secs: (mine.iter().map(|t| t.secs).sum::<f64>() * 10.0).round() / 10.0,
        tool_calls: (!calls.is_empty()).then(|| calls.iter().sum()),
        score,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Verdict {
    Keep,
    Drop,
    Toolable,
    Unclear,
    Harmful,
}

impl Verdict {
    pub fn as_str(self) -> &'static str {
        match self {
            Verdict::Keep => "keep",
            Verdict::Drop => "drop",
            Verdict::Toolable => "toolable",
            Verdict::Unclear => "unclear",
            Verdict::Harmful => "harmful",
        }
    }
}

pub fn toolable_print(trials: &[Trial]) -> Option<String> {
    let failed: Vec<&Trial> = trials
        .iter()
        .filter(|t| t.arm == Some(Arm::Without) && !t.pass && t.error.is_none())
        .collect();
    if failed.is_empty() || failed.iter().any(|t| t.prints.is_empty()) {
        return None;
    }
    let all: BTreeSet<&String> = failed.iter().flat_map(|t| t.prints.iter()).collect();
    let [one] = all.into_iter().collect::<Vec<_>>()[..] else {
        return None;
    };
    proposal(one).map(|_| one.clone())
}

pub fn decide(trials: &[Trial], checked: bool) -> (Verdict, Option<String>) {
    let with = tally(trials, Arm::With);
    let without = tally(trials, Arm::Without);
    let unsure = trials
        .iter()
        .any(|t| t.error.is_some() || t.tokens.is_none());
    if !checked || unsure || with.trials < MIN_TRIALS || without.trials < MIN_TRIALS {
        return (Verdict::Unclear, None);
    }
    let delta = with.rate() - without.rate();
    if delta >= KEEP_DELTA - f64::EPSILON {
        return match toolable_print(trials) {
            Some(print) => (Verdict::Toolable, Some(print)),
            None => (Verdict::Keep, None),
        };
    }
    if delta.abs() < f64::EPSILON {
        let saves = without.tokens > 0
            && (with.tokens as f64) <= (without.tokens as f64) * (1.0 - TOKEN_SAVING);
        return if saves {
            (Verdict::Keep, None)
        } else {
            (Verdict::Drop, None)
        };
    }
    if delta <= -KEEP_DELTA + f64::EPSILON {
        return (Verdict::Harmful, None);
    }
    (Verdict::Unclear, None)
}

pub fn expected_tokens(trials: u32) -> u64 {
    trials as u64 * 2 * TOKENS_PER_TRIAL
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RunState {
    Asked,
    Running,
    Done,
    Failed,
    Declined,
    Stopped,
}

impl RunState {
    pub fn as_str(self) -> &'static str {
        match self {
            RunState::Asked => "asked",
            RunState::Running => "running",
            RunState::Done => "done",
            RunState::Failed => "failed",
            RunState::Declined => "declined",
            RunState::Stopped => "stopped",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct Cost {
    pub tokens: u64,
    pub runner_secs: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EvalRun {
    pub eval: String,
    pub run: String,
    pub project: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub folder: Option<String>,
    pub at_ms: i64,
    pub state: RunState,
    pub arms: Vec<Arm>,
    pub trials: u32,
    pub model: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub eval_hash: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tool: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub judge_model: Option<String>,
    #[serde(default)]
    pub results: BTreeMap<String, Tally>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub verdict: Option<Verdict>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fingerprint: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub card: Option<String>,
    #[serde(default)]
    pub cost: Cost,
    #[serde(default)]
    pub judged: bool,
    #[serde(default)]
    pub checked: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    #[serde(default)]
    pub trial_rows: Vec<Trial>,
}

impl EvalRun {
    pub fn new(project: &str, eval: &EvalDef, run: &str, trials: u32, at_ms: i64) -> EvalRun {
        EvalRun {
            eval: eval.id.clone(),
            run: run.to_string(),
            project: project.to_string(),
            folder: None,
            at_ms,
            state: RunState::Asked,
            arms: Arm::BOTH.to_vec(),
            trials,
            model: String::new(),
            eval_hash: None,
            tool: None,
            judge_model: None,
            results: BTreeMap::new(),
            verdict: None,
            fingerprint: None,
            card: None,
            cost: Cost::default(),
            judged: eval.judged,
            checked: eval.checked(),
            error: None,
            trial_rows: Vec::new(),
        }
    }

    fn tally_and_cost(&mut self) {
        for arm in Arm::BOTH {
            self.results
                .insert(arm.as_str().to_string(), tally(&self.trial_rows, arm));
        }
        self.cost = Cost {
            tokens: self
                .trial_rows
                .iter()
                .map(|t| t.tokens.unwrap_or(0) + t.judge_tokens.unwrap_or(0))
                .sum(),
            runner_secs: (self.trial_rows.iter().map(|t| t.secs).sum::<f64>() * 10.0).round()
                / 10.0,
        };
    }

    pub fn finish(&mut self) {
        self.tally_and_cost();
        let (verdict, print) = decide(&self.trial_rows, self.checked);
        self.verdict = Some(verdict);
        self.fingerprint = print;
        self.state = RunState::Done;
    }

    pub fn finish_stopped(&mut self) {
        self.tally_and_cost();
        self.verdict = None;
        self.fingerprint = None;
        self.state = RunState::Stopped;
    }
}

pub fn run_id(eval: &str, at_ms: i64) -> String {
    let hash = super::config::sha256_hex(format!("{eval}\u{1f}{at_ms}").as_bytes());
    format!("ev_{}", &hash[..12])
}

static LOCK: Mutex<()> = Mutex::new(());

pub struct Store {
    path: PathBuf,
}

impl Store {
    pub fn new(data_dir: &Path) -> Store {
        Store {
            path: data_dir.join(FILE),
        }
    }

    fn load(&self) -> Result<Vec<EvalRun>, String> {
        match std::fs::read(&self.path) {
            Ok(bytes) => serde_json::from_slice(&bytes)
                .map_err(|e| format!("{} does not parse, left as it is: {e}", self.path.display())),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Vec::new()),
            Err(e) => Err(e.to_string()),
        }
    }

    fn save(&self, runs: &[EvalRun]) -> Result<(), String> {
        let dir = self
            .path
            .parent()
            .ok_or_else(|| "no folder for evals".to_string())?;
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
        let text = serde_json::to_vec_pretty(runs).map_err(|e| e.to_string())?;
        let tmp = self.path.with_extension("json.tmp");
        std::fs::write(&tmp, text).map_err(|e| e.to_string())?;
        std::fs::rename(&tmp, &self.path).map_err(|e| e.to_string())
    }

    fn held(&self) -> std::sync::MutexGuard<'static, ()> {
        LOCK.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn runs(&self, project: Option<&str>) -> Vec<EvalRun> {
        let _held = self.held();
        let mut runs: Vec<EvalRun> = self
            .load()
            .unwrap_or_default()
            .into_iter()
            .filter(|r| project.is_none_or(|p| r.project == p))
            .collect();
        runs.sort_by(|a, b| b.at_ms.cmp(&a.at_ms).then(a.run.cmp(&b.run)));
        runs
    }

    pub fn get(&self, run: &str) -> Option<EvalRun> {
        let _held = self.held();
        self.load()
            .unwrap_or_default()
            .into_iter()
            .find(|r| r.run == run)
    }

    pub fn put(&self, run: EvalRun) -> Result<(), String> {
        let _held = self.held();
        let mut runs = self.load()?;
        runs.retain(|r| r.run != run.run);
        runs.push(run);
        runs.sort_by_key(|r| r.at_ms);
        let extra = runs.len().saturating_sub(MAX_RUNS);
        runs.drain(..extra);
        self.save(&runs)
    }

    pub fn update(
        &self,
        run: &str,
        change: impl FnOnce(&mut EvalRun) -> Result<(), String>,
    ) -> Result<EvalRun, String> {
        let _held = self.held();
        let mut runs = self.load()?;
        let row = runs
            .iter_mut()
            .find(|r| r.run == run)
            .ok_or_else(|| format!("no eval run {run}"))?;
        change(row)?;
        let out = row.clone();
        self.save(&runs)?;
        Ok(out)
    }

    pub fn stop_running(&self, reason: &str) -> Result<(), String> {
        let _held = self.held();
        let mut runs = self.load()?;
        let mut changed = false;
        for run in runs.iter_mut().filter(|r| r.state == RunState::Running) {
            run.state = RunState::Failed;
            run.error = Some(reason.to_string());
            changed = true;
        }
        if changed {
            self.save(&runs)?;
        }
        Ok(())
    }
}

#[cfg(test)]
#[path = "evals_tests.rs"]
mod evals_tests;
