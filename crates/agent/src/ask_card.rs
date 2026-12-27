use crate::display::plain;
use crate::permission::{Request, Verdict};
use crate::secrets::Masker;
use crate::tools::bash::network_mark;
use notchling_engine::github::token_shape::NEW_SHAPE;
use regex::Regex;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

pub const BY_CARD: &str = "card";
pub const CARD_NOTE: &str = "ask_card";
pub const TIMEOUT_DEFAULT: u64 = 600;
pub const TIMEOUT_MAX: u64 = 3600;
pub const HIDDEN: &str = "***";
const SUMMARY_MAX: usize = 300;
const REASON_MAX: usize = 300;
const MARK_MAX: usize = 200;
const TOOL_MAX: usize = 80;
const FOLDER_MAX: usize = 200;
const SANDBOX_MARK: &str = " [without sandbox]";
const OUTSIDE_MARK: &str = " [outside the session folder: ";
const MORE_LINES: &str = " more lines)";

static NEXT_KEY: AtomicU64 = AtomicU64::new(0);

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Card {
    pub key: String,
    pub tool: String,
    pub summary: String,
    pub folder: String,
    pub reason: Option<String>,
    pub from_reviewer: bool,
    pub limit: Duration,
}

impl Card {
    pub(crate) fn add(&mut self, told: &str) {
        let room = REASON_MAX.saturating_sub(told.chars().count() + 2);
        self.reason = Some(match self.reason.take() {
            Some(reason) => format!("{} {told}", cut(&reason, room)),
            None => told.to_string(),
        });
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reply {
    Allow,
    Deny,
    Timeout,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Why<'a> {
    Fact(&'a str),
    Reviewer(&'a str),
}

pub trait Cards: Send + Sync {
    fn open(&self, card: &Card) -> Result<String, String>;
    fn wait(&self, id: &str, limit: Duration, cancel: &AtomicBool) -> Result<Reply, String>;
    fn withdraw(&self, id: &str);
}

#[derive(Clone)]
pub struct CardAsk {
    pub cards: Arc<dyn Cards>,
    pub limit: Duration,
    pub cancel: Arc<AtomicBool>,
}

pub fn parse_timeout(text: &str) -> Result<u64, String> {
    text.trim()
        .parse::<u64>()
        .ok()
        .filter(|n| *n > 0)
        .map(|n| n.min(TIMEOUT_MAX))
        .ok_or_else(|| "--ask-timeout needs a whole number of seconds above 0".to_string())
}

pub fn waiting_line(id: &str) -> String {
    format!("Asked on a Notchling card ({id}). Waiting for the answer.")
}

fn flat(text: &str) -> String {
    plain(text).split_whitespace().collect::<Vec<_>>().join(" ")
}

pub fn cut(text: &str, max: usize) -> String {
    let flat = flat(text);
    match flat.char_indices().nth(max) {
        Some((at, _)) => format!("{}…", &flat[..at]),
        None => flat,
    }
}

fn patterns() -> &'static [(Regex, &'static str)] {
    static PATTERNS: OnceLock<Vec<(Regex, &'static str)>> = OnceLock::new();
    PATTERNS.get_or_init(|| {
        [
            (r"(?i)\b(bearer|basic|token)(\s+)[A-Za-z0-9._~+/=-]{8,}", "${1}${2}***"),
            (r"(?i)(\w+://)[^/\s:@]+:[^/\s@]+@", "${1}***@"),
            (
                r"(?i)([?&](?:access_token|token|key|api_key|apikey|secret|password|sig|signature)=)[^&\s'\x22]+",
                "${1}***",
            ),
            (
                r"(?i)\b([A-Za-z0-9_.-]*(?:key|token|secret|password|passwd|pwd|credential|auth)[A-Za-z0-9_.-]*)(\s*=\s*)(\x22[^\x22]*\x22|'[^']*'|[^\s'\x22]+)",
                "${1}${2}***",
            ),
            (
                r"(?i)\b(x-api-key|api[-_]?key|cookie|private[-_]?token)(\s*:\s*)[^\s'\x22]+",
                "${1}${2}***",
            ),
            (
                r"(?i)(--?(?:password|passwd|pass|pwd|token|secret|api-key|apikey|key)(?:\s+|=))(\x22[^\x22]*\x22|'[^']*'|[^\s'\x22]+)",
                "${1}***",
            ),
            (
                r"(\s-(?:u|-user)\s+)(\x22[^\x22:]*:[^\x22]*\x22|'[^':]*:[^']*'|[^\s:'\x22]+:[^\s'\x22]+)",
                "${1}***",
            ),
            (r"(\s-p)([^\s-][^\s]*)", "${1}***"),
            (r"\b(?:sk|pk|rk)-[A-Za-z0-9_-]{8,}", HIDDEN),
            (NEW_SHAPE, HIDDEN),
            (
                r"\bgh[pousr]_[A-Za-z0-9]{16,}(?:[A-Za-z0-9._~+/=-]*[A-Za-z0-9_~+/=-])?",
                HIDDEN,
            ),
            (
                r"\bgithub_pat_[A-Za-z0-9_]{20,}(?:[A-Za-z0-9._~+/=-]*[A-Za-z0-9_~+/=-])?",
                HIDDEN,
            ),
            (r"\bglpat-[A-Za-z0-9_-]{16,}", HIDDEN),
            (r"\bxox[abprs]-[A-Za-z0-9-]{10,}", HIDDEN),
            (r"\bAKIA[0-9A-Z]{16}\b", HIDDEN),
            (r"\bAIza[0-9A-Za-z_-]{30,}", HIDDEN),
            (
                r"\beyJ[A-Za-z0-9_-]{10,}\.[A-Za-z0-9_-]{10,}\.[A-Za-z0-9_-]{10,}",
                HIDDEN,
            ),
        ]
        .into_iter()
        .filter_map(|(pattern, with)| Regex::new(pattern).ok().map(|re| (re, with)))
        .collect()
    })
}

pub fn redact(text: &str) -> String {
    let mut out = text.to_string();
    for (re, with) in patterns() {
        out = re.replace_all(&out, *with).into_owned();
    }
    out
}

fn hide(masker: &Masker, text: &str) -> String {
    redact(&masker.mask(text))
}

fn split_marks(detail: &str) -> (&str, Vec<&str>) {
    let network = network_mark();
    let mut head = detail;
    let mut marks = Vec::new();
    loop {
        let trimmed = head.trim_end();
        if let Some(rest) = trimmed.strip_suffix(SANDBOX_MARK) {
            marks.push(SANDBOX_MARK.trim_start());
            head = rest;
            continue;
        }
        if let Some(rest) = trimmed.strip_suffix(network.as_str()) {
            marks.push(trimmed[rest.len()..].trim_start());
            head = rest;
            continue;
        }
        if trimmed.ends_with(']') {
            if let Some(at) = trimmed.rfind(OUTSIDE_MARK) {
                marks.push(&trimmed[at + 1..]);
                head = &trimmed[..at];
                continue;
            }
        }
        if let Some(body) = trimmed.strip_suffix(MORE_LINES) {
            if let Some(at) = body.rfind('(') {
                let count = &body[at + 1..];
                if !count.is_empty() && count.bytes().all(|b| b.is_ascii_digit()) {
                    marks.push(&trimmed[at..]);
                    head = &trimmed[..at];
                    continue;
                }
            }
        }
        break;
    }
    marks.reverse();
    (head, marks)
}

pub fn summary(detail: &str) -> String {
    let (head, marks) = split_marks(detail);
    let head = flat(head);
    let total = head.chars().count();
    let mut out = match head.char_indices().nth(SUMMARY_MAX) {
        Some((at, _)) => format!(
            "{}… (+{} chars not shown)",
            &head[..at],
            total - SUMMARY_MAX
        ),
        None => head,
    };
    for mark in marks {
        if !out.is_empty() {
            out.push(' ');
        }
        out.push_str(&cut(mark, MARK_MAX));
    }
    out
}

fn fresh_key() -> String {
    let ms = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_millis());
    let n = NEXT_KEY.fetch_add(1, Ordering::SeqCst);
    format!("agent-card-{ms}-{n}")
}

pub(crate) fn card_for(
    req: &Request,
    masker: &Masker,
    why: Option<Why>,
    folder: &str,
    limit: Duration,
) -> Card {
    let (reason, from_reviewer) = match why {
        Some(Why::Fact(text)) => (Some(text), false),
        Some(Why::Reviewer(text)) => (Some(text), true),
        None => (None, false),
    };
    Card {
        key: fresh_key(),
        tool: cut(&hide(masker, req.tool), TOOL_MAX),
        summary: summary(&hide(masker, req.detail)),
        folder: cut(&hide(masker, folder), FOLDER_MAX),
        reason: reason
            .map(|w| cut(&hide(masker, w), REASON_MAX))
            .filter(|w| !w.is_empty()),
        from_reviewer,
        limit,
    }
}

fn refuse(note: &mut dyn FnMut(&str, &str, Option<&str>), reason: String) -> Verdict {
    note("deny", BY_CARD, Some(&reason));
    Verdict::Refused(reason)
}

pub(crate) fn decide(
    ask: &CardAsk,
    card: &Card,
    note: &mut dyn FnMut(&str, &str, Option<&str>),
) -> Verdict {
    let id = match ask.cards.open(card) {
        Ok(id) => id,
        Err(error) => {
            return refuse(
                note,
                format!(
                    "{} needs the user's approval and Notchling couldn't ask on a card ({error}). Skipped; go on without it.",
                    card.tool
                ),
            )
        }
    };
    note("waiting", BY_CARD, Some(&id));
    match ask.cards.wait(&id, card.limit, &ask.cancel) {
        Ok(Reply::Allow) => {
            note("allow", BY_CARD, None);
            Verdict::Run
        }
        Ok(Reply::Deny) => refuse(
            note,
            "The user denied this on the Notchling card. Go on without it.".to_string(),
        ),
        Ok(Reply::Timeout) => {
            ask.cards.withdraw(&id);
            refuse(
                note,
                format!(
                    "No answer on the Notchling card within {} seconds, so this was refused. Go on without it.",
                    card.limit.as_secs()
                ),
            )
        }
        Err(error) => {
            ask.cards.withdraw(&id);
            refuse(
                note,
                format!("The Notchling card couldn't be read ({error}), so this was refused. Go on without it."),
            )
        }
    }
}

#[cfg(test)]
#[path = "ask_card_tests.rs"]
mod tests;
