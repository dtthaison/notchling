use crate::git_index::{GitIndex, Tracked};
use crate::permission::{Request, Verdict};
use crate::provenance::Provenance;
use crate::secrets::Masker;
use crate::shell_confined::Place;
use crate::tools::Class;
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

pub const BY: &str = "reviewer";
pub const DEFAULT_CAP: u32 = 400;
pub const DEFAULT_TOKEN_CAP: u64 = 2_000_000;
pub const INPUT_MAX: usize = 32_000;
pub const EDIT_INPUT_MAX: usize = 64 * 1024;

pub(crate) fn input_max(class: Class) -> usize {
    if class == Class::Edit {
        EDIT_INPUT_MAX
    } else {
        INPUT_MAX
    }
}
pub(crate) const QUOTES: &str =
    "The call quotes text a tool returned in this session, so the user decides.";
pub(crate) const RUNS_WRITTEN: &str =
    "The call runs a file written in this session, so the user decides.";
pub(crate) const RUNS_UNCOMMITTED: &str =
    "The call runs a file that Git doesn't have unchanged, so the user decides.";
pub(crate) const CHANGED_SINCE: &str =
    "A file the reviewer judged changed before the run, so the user decides.";
pub(crate) const SANDBOXED_FIRST: &str = "Ran in the sandbox instead of asking.";
pub(crate) const SANDBOXED_NOTE: &str = "[Ran inside the sandbox. If the sandbox is what stopped it, the same call with unsandboxed: true asks the user. The steps before the stop have already run, so ask only for what is left.]";
pub(crate) const NETWORK_FIRST: &str = "Ran in the sandbox with the network on instead of asking.";
pub(crate) const NETWORK_NOTE: &str = "[Ran inside the sandbox with the network on. For a command that needs only the network, set network: true yourself. If the sandbox is what stopped it, the same call with unsandboxed: true asks the user. The steps before the stop have already run, so ask only for what is left.]";
pub(crate) const OFFLINE_FIRST: &str = "Ran in the sandbox without the network instead of asking.";
pub(crate) const OFFLINE_NOTE: &str = "[Ran inside the sandbox without the network, since nothing in it is known to need one. If it does need the network, the same call with network: true asks the user. The steps before a stop have already run, so ask only for what is left.]";
pub(crate) const NO_REVIEWER: &str = "Auto mode has no reviewer here, so the user decides.";
pub(crate) const TOO_LONG: &str =
    "The call is too long for the reviewer to read in full, so the user decides.";
pub const SATURATED: &str = "Auto mode: this session has read more text than it can track, so calls that act outside the sandbox now ask you.";
pub const SPENT_NOTE: &str = "reviewer";
const REASON_MAX: usize = 300;
const ANSWER_TOKENS: u64 = 64;

pub struct Review<'a> {
    pub tool: &'a str,
    pub detail: &'a str,
    pub input: &'a str,
    pub goal: &'a str,
    pub recent: &'a str,
    pub reach: &'a str,
    pub quoted: bool,
    pub inline: bool,
    pub unread: bool,
    pub secret: Option<&'a str>,
    pub files: &'a [RunFile],
    pub deny_rules: &'a [String],
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Ruling {
    Allow(String),
    Deny(String),
    Ask(String),
}

pub fn estimate(review: &Review) -> u64 {
    let chars = review.tool.len()
        + review.detail.len()
        + review.input.len()
        + review.goal.len()
        + review.recent.len()
        + review
            .files
            .iter()
            .map(|file| file.name.len() + file.text.as_ref().map_or(0, String::len))
            .sum::<usize>()
        + review.deny_rules.iter().map(String::len).sum::<usize>();
    (chars as u64) / 4 + ANSWER_TOKENS
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Tally {
    pub allowed: u32,
    pub asked: u32,
    pub denied: u32,
}

pub struct Decided<'a> {
    pub tool: &'a str,
    pub state: &'a str,
    pub model: Option<&'a str>,
    pub unreached: Option<&'a str>,
    pub reason: &'a str,
}

pub trait ReviewLog: Send + Sync {
    fn decided(&self, decided: &Decided);
}

pub fn review_args(session: &str, decided: &Decided) -> Value {
    let mut args = serde_json::json!({
        "session": session,
        "tool": decided.tool,
        "verdict": decided.state,
        "reasonChars": decided.reason.chars().count(),
    });
    if let Some(model) = decided.model {
        args["model"] = Value::String(model.to_string());
    }
    if let Some(unreached) = decided.unreached {
        args["unreached"] = Value::String(unreached.to_string());
    }
    args
}

pub(crate) const BUSY: &str = "busy";

pub struct Waiting<'a> {
    pub stop: &'a AtomicBool,
    pub busy: &'a mut dyn FnMut(),
    pub tokens_left: u64,
}

pub trait Reviewer: Send + Sync {
    fn review(&self, review: &Review) -> Result<Ruling, String>;

    fn model(&self) -> Option<String> {
        None
    }

    fn unreached(&self) -> Option<String> {
        None
    }

    fn review_spending(&self, review: &Review) -> (Result<Ruling, String>, u64) {
        (self.review(review), estimate(review))
    }

    fn review_waiting(&self, review: &Review, _: Waiting) -> (Result<Ruling, String>, u64) {
        self.review_spending(review)
    }
}

pub(crate) struct Auto {
    reviewer: Option<Arc<dyn Reviewer>>,
    used: u32,
    cap: u32,
    tokens: u64,
    token_cap: u64,
    before: (u32, u64),
    seen: Provenance,
    tracked: Arc<dyn Tracked>,
    folder: Option<PathBuf>,
    temp: Option<PathBuf>,
    place: Place,
    offline: bool,
    goal: String,
    recent: String,
    stop: Arc<AtomicBool>,
    tally: Tally,
    log: Option<Arc<dyn ReviewLog>>,
}

impl Default for Auto {
    fn default() -> Self {
        Auto {
            reviewer: None,
            used: 0,
            cap: DEFAULT_CAP,
            tokens: 0,
            token_cap: DEFAULT_TOKEN_CAP,
            before: (0, 0),
            seen: Provenance::default(),
            tracked: Arc::new(GitIndex),
            folder: None,
            temp: None,
            place: Place::default(),
            offline: false,
            goal: String::new(),
            recent: String::new(),
            stop: Arc::default(),
            tally: Tally::default(),
            log: None,
        }
    }
}

fn short(text: &str) -> String {
    let text = text.trim();
    match text.char_indices().nth(REASON_MAX) {
        Some((at, _)) => format!("{}…", &text[..at]),
        None => text.to_string(),
    }
}

pub(crate) fn call_detail(detail: &str) -> String {
    short(detail)
}

pub(crate) fn capped(cap: u32) -> String {
    format!("The reviewer's limit of {cap} calls for this message is used up, so the user decides.")
}

pub(crate) fn over_budget(cap: u64) -> String {
    format!(
        "The reviewer's budget of {cap} tokens for this message is used up, so the user decides."
    )
}

pub(crate) fn unanswered(error: &str) -> String {
    format!(
        "The reviewer gave no usable answer ({}), so the user decides.",
        short(error)
    )
}

pub fn spent_text(calls: u32, tokens: u64) -> String {
    format!("The reviewer has decided {calls} calls ({tokens} tokens) in this session.")
}

pub fn parse_spent(text: &str) -> Option<(u32, u64)> {
    let numbers = text
        .split(|c: char| !c.is_ascii_digit())
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>();
    match numbers.as_slice() {
        [calls, tokens] => Some((calls.parse().ok()?, tokens.parse().ok()?)),
        _ => None,
    }
}

pub fn parse_ruling(text: &str) -> Result<Ruling, String> {
    const UNPARSABLE: &str = "the answer wasn't the JSON verdict";
    let text = text.trim();
    let text = text
        .strip_prefix("```json")
        .or_else(|| text.strip_prefix("```"))
        .and_then(|t| t.trim_end().strip_suffix("```"))
        .unwrap_or(text)
        .trim();
    let value: Value = serde_json::from_str(text).map_err(|_| UNPARSABLE.to_string())?;
    let reason = short(value.get("reason").and_then(Value::as_str).unwrap_or(""));
    let decision = value
        .get("decision")
        .and_then(Value::as_str)
        .map(|d| d.trim().to_ascii_lowercase());
    match decision.as_deref() {
        Some("allow") => Ok(Ruling::Allow(reason)),
        Some("deny") => Ok(Ruling::Deny(reason)),
        Some("ask") => Ok(Ruling::Ask(reason)),
        _ => Err(UNPARSABLE.to_string()),
    }
}

impl Auto {
    pub fn set_reviewer(&mut self, reviewer: Arc<dyn Reviewer>) {
        self.reviewer = Some(reviewer);
    }

    pub fn set_log(&mut self, log: Arc<dyn ReviewLog>) {
        self.log = Some(log);
    }

    pub fn model(&self) -> Option<String> {
        self.reviewer.as_ref().and_then(|r| r.model())
    }

    pub fn unreached(&self) -> Option<String> {
        self.reviewer.as_ref().and_then(|r| r.unreached())
    }

    pub fn tally(&self) -> Tally {
        self.tally
    }

    pub fn decided(&mut self, tool: &str, state: &str, reason: &str) {
        match state {
            "allow" => self.tally.allowed += 1,
            "deny" => self.tally.denied += 1,
            _ => self.tally.asked += 1,
        }
        if let Some(log) = &self.log {
            let model = self.model();
            let unreached = self.unreached();
            log.decided(&Decided {
                tool,
                state,
                model: model.as_deref(),
                unreached: unreached.as_deref(),
                reason,
            });
        }
    }

    pub fn observe_local(&mut self, text: &str) {
        self.seen.observe_local(text);
    }

    pub fn observe(&mut self, tool: &str, text: &str) {
        self.seen.observe_from(tool, text);
    }

    pub fn start_message(&mut self) {
        self.before = (self.used, self.tokens);
    }

    pub fn wrote(&mut self, path: &Path) {
        self.seen.wrote(path);
    }

    pub fn ran_sandboxed(&mut self, command: &str) {
        self.seen.ran_sandboxed(command);
    }

    pub fn already_ran(&self, command: &str) -> bool {
        self.seen.already_ran(command)
    }

    pub fn tried(&mut self, command: &str) {
        self.seen.tried(command);
    }

    pub fn wrote_by(&mut self, command: &str) {
        self.seen.wrote_by(command, self.folder.as_deref());
    }

    pub fn saturated_news(&mut self) -> bool {
        self.seen.saturated_news()
    }

    pub fn keep(&mut self, before: &mut Auto) {
        std::mem::swap(&mut self.seen, &mut before.seen);
        self.used = self.used.max(before.used);
        self.tokens = self.tokens.max(before.tokens);
        self.before = before.before;
        self.tally = Tally {
            allowed: self.tally.allowed.max(before.tally.allowed),
            asked: self.tally.asked.max(before.tally.asked),
            denied: self.tally.denied.max(before.tally.denied),
        };
        if self.log.is_none() {
            self.log = before.log.take();
        }
        if self.folder.is_none() {
            self.folder = before.folder.take();
        }
    }

    pub fn set_folder(&mut self, folder: PathBuf) {
        self.folder = Some(folder);
    }

    pub fn set_stop(&mut self, stop: Arc<AtomicBool>) {
        self.stop = stop;
    }

    pub fn set_sandbox_reach(&mut self, offline: bool, temp: PathBuf, place: Place) {
        self.offline = offline;
        self.temp = Some(temp);
        self.place = place;
    }

    pub fn offline(&self) -> bool {
        self.offline
    }

    pub fn set_context(&mut self, goal: String, recent: String) {
        self.goal = goal;
        self.recent = recent;
    }

    pub fn spent(&self) -> (u32, u64) {
        (self.used, self.tokens)
    }

    pub fn restore_spent(&mut self, calls: u32, tokens: u64) {
        self.used = self.used.max(calls);
        self.tokens = self.tokens.max(tokens);
    }

    pub fn quotes(&self, input: &Value) -> bool {
        self.seen
            .quotes_beyond_paths(input, self.folder.as_deref(), self.temp.as_deref())
    }

    fn quotes_command(&self, command: &str) -> bool {
        self.quotes(&serde_json::json!({ "command": command }))
    }

    pub fn fetched(&mut self, url: &str) {
        self.seen.fetched(url);
    }

    fn quotes_fetch(&self, input: &Value, web: bool) -> bool {
        self.seen
            .quotes_fetch(input, web, self.folder.as_deref(), self.temp.as_deref())
    }

    pub fn ran(&mut self, command: &str) {
        if !self.quotes_command(command) {
            self.seen.ran(command);
        }
    }

    pub fn review(
        &mut self,
        req: &Request,
        input: &Value,
        look: &Look,
        reach: &str,
        masker: &Masker,
        note: &mut dyn FnMut(&str, &str, Option<&str>),
    ) -> Option<Verdict> {
        let shown = masker.mask(&input.to_string());
        let detail = masker.mask(req.detail);
        let held = if self.reviewer.is_none() {
            Some(NO_REVIEWER.to_string())
        } else if self.used.saturating_sub(self.before.0) >= self.cap {
            Some(capped(self.cap))
        } else if self.tokens.saturating_sub(self.before.1) >= self.token_cap {
            Some(over_budget(self.token_cap))
        } else if shown.chars().count() > input_max(req.class)
            || detail.chars().count() > input_max(req.class)
        {
            Some(TOO_LONG.to_string())
        } else {
            None
        };
        if let Some(reason) = held {
            self.decided(req.tool, "ask", &reason);
            note("ask", BY, Some(&reason));
            return None;
        }
        let reviewer = self.reviewer.clone()?;
        self.used += 1;
        let goal = masker.mask(&self.goal);
        let recent = masker.mask(&self.recent);
        let review = Review {
            tool: req.tool,
            detail: &detail,
            input: &shown,
            goal: &goal,
            recent: &recent,
            reach,
            quoted: look.quoted,
            inline: look.inline,
            unread: look.unread,
            secret: look.secret.as_deref(),
            files: &look.files,
            deny_rules: &look.deny_rules,
        };
        let used_up = self.tokens.saturating_sub(self.before.1);
        let waiting = Waiting {
            stop: &self.stop,
            busy: &mut || note(BUSY, BY, None),
            tokens_left: self.token_cap.saturating_sub(used_up),
        };
        let (ruling, tokens) = reviewer.review_waiting(&review, waiting);
        self.tokens = self.tokens.saturating_add(tokens);
        if ruling.is_err() && self.stop.load(Ordering::SeqCst) {
            return Some(Verdict::Refused(crate::run::CANCELLED_BEFORE_RUN.into()));
        }
        match ruling {
            Ok(Ruling::Allow(reason)) => {
                let reason = if reason.is_empty() {
                    "The reviewer allowed this.".to_string()
                } else {
                    reason
                };
                self.decided(req.tool, "allow", &reason);
                note("allow", BY, Some(&reason));
                Some(Verdict::Run)
            }
            Ok(Ruling::Deny(reason)) => {
                let text = if reason.is_empty() {
                    "The reviewer refused this call. Find another way, or ask the user.".to_string()
                } else {
                    format!("The reviewer refused this call: {reason} Find another way, or ask the user.")
                };
                self.decided(req.tool, "deny", &text);
                note("deny", BY, Some(&text));
                Some(Verdict::Refused(text))
            }
            Ok(Ruling::Ask(reason)) => {
                let text = if reason.is_empty() {
                    "The reviewer wants the user to decide.".to_string()
                } else {
                    reason
                };
                self.decided(req.tool, "ask", &text);
                note("ask", BY, Some(&text));
                None
            }
            Err(error) => {
                let text = unanswered(&error);
                self.decided(req.tool, "ask", &text);
                note("ask", BY, Some(&text));
                None
            }
        }
    }
}

#[path = "auto_look.rs"]
mod look;
pub use look::RunFile;
pub(crate) use look::{Call, First, Look};

#[cfg(test)]
#[path = "auto_review_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "auto_review_log_tests.rs"]
mod log_tests;

#[cfg(all(test, unix))]
#[path = "auto_quote_tests.rs"]
mod quote_tests;
