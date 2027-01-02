use super::config::sha256_hex;
use super::runner::{RunResult, StepResult, Verdict};
use super::turn_end::TurnTool;
use notchling_locale as t;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

pub const FILE: &str = "checks/gate.json";
pub use super::gate_limits::{MAX_RETRIES, RETRIES_RANGE};
pub const BUDGET_SECONDS: u64 = 60;
pub const BUDGET_RANGE: (u64, u64) = (10, 240);
pub const HOOK_SLACK_SECONDS: u64 = 5;
pub const SLOT_SLACK_SECONDS: u64 = 15;
pub const MAX_REASON: usize = 600;
pub const MAX_SESSIONS: usize = 512;
pub const MAX_PROJECTS: usize = 2_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum OnTimeout {
    #[default]
    Pass,
    Block,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectGate {
    pub on: bool,
    #[serde(default = "default_retries")]
    pub max_retries: u32,
    #[serde(default)]
    pub on_timeout: OnTimeout,
    #[serde(default)]
    pub headless: bool,
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub feedback: BTreeSet<TurnTool>,
    #[serde(default, skip_serializing_if = "is_false")]
    pub warm: bool,
    #[serde(default, skip_serializing_if = "is_false")]
    pub turned_off: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from: Option<String>,
}

fn is_false(on: &bool) -> bool {
    !*on
}

fn default_retries() -> u32 {
    MAX_RETRIES
}

impl Default for ProjectGate {
    fn default() -> Self {
        ProjectGate {
            on: false,
            max_retries: MAX_RETRIES,
            on_timeout: OnTimeout::Pass,
            headless: false,
            feedback: BTreeSet::new(),
            warm: false,
            turned_off: false,
            from: None,
        }
    }
}

impl ProjectGate {
    pub fn retries(&self) -> u32 {
        self.max_retries.clamp(RETRIES_RANGE.0, RETRIES_RANGE.1)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GateChange {
    pub field: &'static str,
    pub tool: Option<TurnTool>,
    pub from: String,
    pub to: String,
    pub stricter: bool,
}

pub(super) fn on_off(on: bool) -> String {
    if on { "on" } else { "off" }.to_string()
}

pub(super) fn timeout_word(on_timeout: OnTimeout) -> String {
    match on_timeout {
        OnTimeout::Pass => "pass",
        OnTimeout::Block => "block",
    }
    .to_string()
}

pub fn changes(before: &ProjectGate, after: &ProjectGate) -> Vec<GateChange> {
    let mut out = Vec::new();
    if before.retries() != after.retries() {
        out.push(GateChange {
            field: "maxRetries",
            tool: None,
            from: before.retries().to_string(),
            to: after.retries().to_string(),
            stricter: after.retries() > before.retries(),
        });
    }
    if before.on_timeout != after.on_timeout {
        out.push(GateChange {
            field: "onTimeout",
            tool: None,
            from: timeout_word(before.on_timeout),
            to: timeout_word(after.on_timeout),
            stricter: after.on_timeout == OnTimeout::Block,
        });
    }
    for tool in TurnTool::ALL {
        let was = before.feedback.contains(&tool);
        let now = after.feedback.contains(&tool);
        if was != now {
            out.push(GateChange {
                field: "feedback",
                tool: Some(tool),
                from: on_off(was),
                to: on_off(now),
                stricter: false,
            });
        }
    }
    if before.warm != after.warm {
        out.push(GateChange {
            field: "warmStart",
            tool: None,
            from: on_off(before.warm),
            to: on_off(after.warm),
            stricter: false,
        });
    }
    out
}

pub fn budget_seconds(set_budget: Option<u64>) -> u64 {
    set_budget
        .unwrap_or(BUDGET_SECONDS)
        .clamp(BUDGET_RANGE.0, BUDGET_RANGE.1)
}

pub struct GateSettings {
    path: PathBuf,
    lock: Mutex<()>,
}

impl GateSettings {
    pub fn new(data_dir: &Path) -> GateSettings {
        GateSettings {
            path: data_dir.join(FILE),
            lock: Mutex::new(()),
        }
    }

    fn read(&self) -> BTreeMap<String, ProjectGate> {
        std::fs::read(&self.path)
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default()
    }

    pub fn all(&self) -> BTreeMap<String, ProjectGate> {
        let _held = self.lock.lock().unwrap_or_else(|e| e.into_inner());
        self.read()
    }

    pub fn get(&self, project: &str) -> ProjectGate {
        self.all().remove(project).unwrap_or_default()
    }

    pub fn put(&self, project: &str, gate: ProjectGate) -> Result<(), String> {
        let _held = self.lock.lock().unwrap_or_else(|e| e.into_inner());
        self.put_held(project, gate)
    }

    pub fn remove_where<F: Fn(&str, &ProjectGate) -> bool>(
        &self,
        drop: F,
    ) -> Result<usize, String> {
        let _held = self.lock.lock().unwrap_or_else(|e| e.into_inner());
        let mut rows = self.read();
        let before = rows.len();
        rows.retain(|project, gate| !drop(project, gate));
        let removed = before - rows.len();
        if removed == 0 {
            return Ok(0);
        }
        self.write_rows(&rows).map(|()| removed)
    }

    pub fn restore_if(
        &self,
        project: &str,
        expected: &ProjectGate,
        gate: ProjectGate,
    ) -> Result<bool, String> {
        let _held = self.lock.lock().unwrap_or_else(|e| e.into_inner());
        if self.read().remove(project).unwrap_or_default() != *expected {
            return Ok(false);
        }
        self.put_held(project, gate).map(|()| true)
    }

    fn put_held(&self, project: &str, gate: ProjectGate) -> Result<(), String> {
        let mut rows = self.read();
        if !gate.on && is_plain(&gate) {
            rows.remove(project);
        } else {
            rows.insert(project.to_string(), gate);
        }
        if rows.len() > MAX_PROJECTS {
            return Err("too many projects with a gate".to_string());
        }
        self.write_rows(&rows)
    }

    fn write_rows(&self, rows: &BTreeMap<String, ProjectGate>) -> Result<(), String> {
        let dir = self
            .path
            .parent()
            .ok_or_else(|| "no folder for the gate".to_string())?;
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
        let text = serde_json::to_vec_pretty(rows).map_err(|e| e.to_string())?;
        let tmp = self.path.with_extension("json.tmp");
        std::fs::write(&tmp, text).map_err(|e| e.to_string())?;
        std::fs::rename(&tmp, &self.path).map_err(|e| e.to_string())
    }
}

fn is_plain(gate: &ProjectGate) -> bool {
    let plain = ProjectGate::default();
    gate.max_retries == plain.max_retries
        && gate.on_timeout == plain.on_timeout
        && gate.headless == plain.headless
        && gate.feedback.is_empty()
        && !gate.warm
        && !gate.turned_off
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum PassReason {
    Off,
    Paused,
    Headless,
    NoConfig,
    NotApproved,
    HashChanged,
    NoSandbox,
    Unchanged,
    RetriesSpent,
    Timeout,
    Busy,
    MachineBusy,
    Queued,
    Green,
    GaveUp,
    CouldNotRun,
}

impl PassReason {
    pub fn as_str(self) -> &'static str {
        match self {
            PassReason::Off => "off",
            PassReason::Paused => "paused",
            PassReason::Headless => "headless",
            PassReason::NoConfig => "no_config",
            PassReason::NotApproved => "not_approved",
            PassReason::HashChanged => "hash_changed",
            PassReason::NoSandbox => "no_sandbox",
            PassReason::Unchanged => "unchanged",
            PassReason::RetriesSpent => "retries_spent",
            PassReason::Timeout => "timeout",
            PassReason::Busy => "busy",
            PassReason::MachineBusy => "machine_busy",
            PassReason::Queued => "queued",
            PassReason::Green => "green",
            PassReason::GaveUp => "gave_up",
            PassReason::CouldNotRun => "could_not_run",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    Pass(PassReason),
    Block {
        reason: String,
        attempt: u32,
        fingerprint: String,
    },
    GaveUp {
        summary: String,
        attempts: u32,
        card: bool,
    },
    NotRun {
        note: String,
    },
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Chain {
    pub attempts: u32,
    pub last_fingerprint: Option<String>,
    pub last_summary: Option<String>,
    pub carded: bool,
    pub paused: bool,
    #[serde(skip)]
    pub fresh: bool,
    pub tree: Option<String>,
}

#[derive(Debug, Default)]
pub struct GateBook {
    chains: BTreeMap<String, Chain>,
    order: Vec<String>,
}

impl GateBook {
    pub fn chain(&self, session: &str) -> Option<&Chain> {
        self.chains.get(session)
    }

    fn entry(&mut self, session: &str) -> &mut Chain {
        if !self.chains.contains_key(session) {
            if self.chains.len() >= MAX_SESSIONS && !self.order.is_empty() {
                let oldest = self.order.remove(0);
                self.chains.remove(&oldest);
            }
            self.order.push(session.to_string());
        }
        self.chains.entry(session.to_string()).or_default()
    }

    pub fn pause(&mut self, session: &str, paused: bool) {
        if paused {
            self.entry(session).paused = true;
        } else if let Some(chain) = self.chains.get_mut(session) {
            chain.paused = false;
        }
    }

    pub fn begin(&mut self, session: &str, stop_hook_active: bool, max: u32) -> Option<PassReason> {
        let chain = self.entry(session);
        if chain.paused {
            return Some(PassReason::Paused);
        }
        if !stop_hook_active {
            chain.fresh = true;
            return None;
        }
        if chain.attempts >= max {
            return Some(PassReason::RetriesSpent);
        }
        None
    }

    pub fn unchanged(&mut self, session: &str, tree: &str) -> bool {
        let chain = self.entry(session);
        chain.tree.as_deref() == Some(tree) && chain.attempts == 0
    }

    pub fn passed_at(&mut self, session: &str, tree: &str) {
        self.entry(session).tree = Some(tree.to_string());
    }

    pub fn busy(&mut self, session: &str) -> Outcome {
        let chain = self.entry(session);
        chain.tree = None;
        chain.fresh = false;
        Outcome::Pass(PassReason::MachineBusy)
    }

    pub fn record(&mut self, session: &str, result: &RunResult, max: u32) -> Outcome {
        let chain = self.entry(session);
        if result.verdict == Verdict::Pass || result.verdict == Verdict::Skipped {
            let paused = chain.paused;
            let tree = chain.tree.take();
            *chain = Chain {
                paused,
                tree,
                ..Chain::default()
            };
            return Outcome::Pass(PassReason::Green);
        }
        chain.tree = None;
        if let Some(note) = not_run_note(result) {
            chain.fresh = false;
            return Outcome::NotRun { note };
        }
        let summary = summary(result);
        let print = fingerprint(result);
        if chain.fresh && chain.last_fingerprint.as_deref() != Some(print.as_str()) {
            chain.attempts = 0;
            chain.carded = false;
        }
        chain.fresh = false;
        chain.attempts += 1;
        chain.last_fingerprint = Some(print.clone());
        chain.last_summary = Some(summary.clone());
        if chain.attempts >= max {
            let card = !chain.carded;
            chain.carded = true;
            return Outcome::GaveUp {
                summary,
                attempts: chain.attempts,
                card,
            };
        }
        Outcome::Block {
            reason: summary,
            attempt: chain.attempts,
            fingerprint: print,
        }
    }

    pub fn timed_out(
        &mut self,
        session: &str,
        on_timeout: OnTimeout,
        budget: u64,
        max: u32,
    ) -> Outcome {
        if on_timeout == OnTimeout::Pass {
            return Outcome::Pass(PassReason::Timeout);
        }
        let chain = self.entry(session);
        chain.fresh = false;
        chain.attempts += 1;
        if chain.attempts >= max {
            return Outcome::Pass(PassReason::Timeout);
        }
        Outcome::Block {
            reason: t::inbox::checks_gate_unfinished(&budget.to_string()),
            attempt: chain.attempts,
            fingerprint: "timeout".to_string(),
        }
    }
}

fn failing(result: &RunResult) -> impl Iterator<Item = &StepResult> {
    result
        .steps
        .iter()
        .filter(|s| s.verdict != Verdict::Pass && s.verdict != Verdict::Skipped)
}

fn verdict_word(v: Verdict) -> &'static str {
    match v {
        Verdict::Pass => t::inbox::checks_gate_passed(),
        Verdict::Fail => t::inbox::checks_gate_step_failed(),
        Verdict::Timeout => t::inbox::checks_gate_timed_out(),
        Verdict::Error => t::inbox::checks_gate_could_not_run(),
        Verdict::Skipped => t::inbox::checks_gate_skipped(),
    }
}

fn last_line(output: &str) -> Option<&str> {
    output.lines().rev().map(str::trim).find(|l| !l.is_empty())
}

fn telling_line(output: &str) -> Option<&str> {
    const MARKS: [&str; 4] = ["error", "fail", "panicked", "denied"];
    output
        .lines()
        .rev()
        .map(str::trim)
        .find(|l| {
            let lower = l.to_ascii_lowercase();
            !lower.starts_with("test result: ok") && MARKS.iter().any(|m| lower.contains(m))
        })
        .or_else(|| last_line(output).filter(|l| !looks_passed(l)))
}

fn looks_passed(line: &str) -> bool {
    let lower = line.to_ascii_lowercase();
    lower == "ok" || lower.starts_with("ok ") || lower.starts_with("ok (") || lower == "passed"
}

fn was_not_started(step: &StepResult) -> bool {
    let mark = t::inbox::checks_gate_spawn_failed("");
    step.verdict == Verdict::Error
        && step.exit.is_none()
        && step.output.starts_with(mark.trim_end())
}

pub fn only_timed_out(result: &RunResult) -> bool {
    let mut steps = failing(result).peekable();
    steps.peek().is_some() && steps.all(|s| s.verdict == Verdict::Timeout)
}

pub fn not_run_note(result: &RunResult) -> Option<String> {
    let steps: Vec<&StepResult> = failing(result).collect();
    if steps.is_empty() || !steps.iter().all(|s| was_not_started(s)) {
        return None;
    }
    let parts: Vec<String> = steps
        .iter()
        .map(|step| match last_line(&step.output) {
            Some(line) => format!("{}: {line}", step.id),
            None => t::inbox::checks_gate_step(&step.id, verdict_word(step.verdict)),
        })
        .collect();
    let mut text = t::inbox::checks_gate_not_run(&parts.join("; "));
    if text.len() > MAX_REASON {
        let mut cut = MAX_REASON;
        while !text.is_char_boundary(cut) {
            cut -= 1;
        }
        text.truncate(cut);
        text.push('…');
    }
    Some(text)
}

pub fn could_not_run(result: &RunResult) -> Option<String> {
    let steps: Vec<&StepResult> = failing(result).collect();
    if steps.is_empty() || !steps.iter().all(|s| was_not_started(s)) {
        return None;
    }
    let names: Vec<&str> = steps.iter().map(|s| s.id.as_str()).collect();
    Some(t::inbox::checks_gate_not_run(&names.join(", ")))
}

pub fn summary(result: &RunResult) -> String {
    let mut parts: Vec<String> = Vec::new();
    for step in failing(result) {
        let mut part = t::inbox::checks_gate_step(&step.id, verdict_word(step.verdict));
        match (step.verdict, step.exit) {
            (Verdict::Fail, Some(code)) => {
                part.push(' ');
                part.push_str(&t::inbox::checks_gate_exit(&code.to_string()));
                if let Some(line) = telling_line(&step.output) {
                    part.push_str(": ");
                    part.push_str(line);
                }
            }
            _ => {
                if let Some(line) = last_line(&step.output) {
                    part.push_str(": ");
                    part.push_str(line);
                }
            }
        }
        parts.push(part);
    }
    if parts.is_empty() {
        parts.push(t::inbox::checks_gate_step(
            &result.set,
            verdict_word(result.verdict),
        ));
    }
    let mut text = t::inbox::checks_gate_failed(&parts.join("; "));
    if text.len() > MAX_REASON {
        let mut cut = MAX_REASON;
        while !text.is_char_boundary(cut) {
            cut -= 1;
        }
        text.truncate(cut);
        text.push('…');
    }
    text
}

fn normalize(line: &str) -> String {
    line.chars()
        .map(|c| if c.is_ascii_digit() { '0' } else { c })
        .collect()
}

pub fn fingerprint(result: &RunResult) -> String {
    let mut text = String::new();
    for step in failing(result) {
        text.push_str(&step.id);
        text.push('\u{1f}');
        text.push_str(verdict_word(step.verdict));
        text.push('\u{1f}');
        if let Some(line) = last_line(&step.output) {
            text.push_str(&normalize(line));
        }
        text.push('\u{1e}');
    }
    sha256_hex(text.as_bytes())[..16].to_string()
}

pub fn block_json(reason: &str) -> serde_json::Value {
    serde_json::json!({"decision": "block", "reason": reason})
}

#[cfg(test)]
#[path = "gate_tests.rs"]
mod gate_tests;
