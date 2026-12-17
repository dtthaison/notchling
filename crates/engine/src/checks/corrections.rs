use super::config::sha256_hex;
use super::ledger::{Example, Hit, Kind, Ledger, Print, Row, Source, DAY_MS, MAX_KEY, WINDOW_DAYS};
use crate::transcript::model::{Conversation, ItemKind};
use notchling_locale as t;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

pub const FILE: &str = "checks/corrections.json";
pub const PREFIX: &str = "correction:";
pub const ROLE: &str = "read";
pub const BATCH: usize = 10;
pub const DAILY_CAP: usize = 40;
pub const MAX_SAID: usize = 300;
pub const MAX_AFTER: usize = 300;
pub const MAX_LONG: usize = 400;
pub const MAX_LINE: usize = 200;
pub const MAX_TOKEN: usize = 32;
pub const MAX_SEEN: usize = 2_000;
pub const MAX_WORDS: usize = 8;
pub const MAX_CODE: usize = 32;
pub const CLASSIFY_FAILED: &str = "classify_failed";
pub const LEDGER_FAILED: &str = "ledger_failed";
pub const STORE_FAILED: &str = "store_failed";

pub fn code_of(error: &str) -> String {
    let fits = !error.is_empty()
        && error.len() <= MAX_CODE
        && error.chars().all(|c| c.is_ascii_lowercase() || c == '_');
    if fits {
        error.to_string()
    } else {
        CLASSIFY_FAILED.to_string()
    }
}

const SECRET_STARTS: &[&str] = &[
    "sk-",
    "ghp_",
    "gho_",
    "ghs_",
    "github_pat_",
    "xoxb-",
    "xoxp-",
];

const SECRET_MARKS: &[&str] = &[
    "bearer",
    "key=",
    "token=",
    "secret=",
    "password=",
    "-----begin",
];

fn secret_word(word: &str) -> bool {
    let lower = word
        .trim_start_matches(|c: char| !c.is_alphanumeric())
        .to_lowercase();
    SECRET_STARTS.iter().any(|m| lower.starts_with(m))
        || SECRET_MARKS.iter().any(|m| lower.contains(m))
        || token_like(word)
}

const OPENERS: &[&str] = &[
    "no",
    "nope",
    "wrong",
    "stop",
    "don't",
    "dont",
    "do not",
    "never",
    "not",
    "again",
    "actually",
    "instead",
    "undo",
    "revert",
    "why did you",
    "why are you",
    "why do you",
    "i said",
    "i told you",
    "i asked",
    "you forgot",
    "you didn't",
    "you did not",
    "you missed",
    "that's not",
    "that is not",
    "please don't",
    "please do not",
    "sai",
    "đừng",
    "không phải",
];

const PHRASES: &[&str] = &[
    "i said",
    "i told you",
    "i asked you",
    "as i said",
    "i already told",
    "you forgot",
    "you keep",
    "you always",
    "every time",
    "how many times",
    "not what i",
    "stop doing",
    "don't do",
    "do not do",
    "please stop",
    "you shouldn't",
    "you should not",
    "never do",
    "wrong again",
    "tôi đã nói",
    "lại nữa",
    "sai rồi",
];

const STOP_WORDS: &[&str] = &[
    "a", "an", "the", "to", "of", "and", "or", "in", "on", "for", "with", "be", "is", "are", "it",
    "its",
];

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Candidate {
    pub id: String,
    pub session: String,
    pub at_ms: i64,
    pub said: String,
    pub after: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Verdict {
    pub id: String,
    pub correction: bool,
    pub label: Option<String>,
}

pub trait Classifier: Send + Sync {
    fn classify(
        &self,
        project: &str,
        batch: &[Candidate],
        known: &[String],
    ) -> Result<Vec<Verdict>, String>;
}

pub trait Chats {
    fn sessions(&self, project: &str) -> Vec<(String, Conversation)>;
}

fn token_like(word: &str) -> bool {
    let word = word.trim_matches(|c: char| !c.is_alphanumeric());
    word.chars().count() >= MAX_TOKEN
        && word
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '/' | '=' | '_' | '-'))
}

pub fn looks_like_paste(text: &str) -> bool {
    text.contains("```")
        || text.lines().any(|l| l.chars().count() > MAX_LINE)
        || text.split_whitespace().any(secret_word)
}

pub fn redact(text: &str) -> String {
    if !looks_like_paste(text) {
        return text.to_string();
    }
    text.split_whitespace()
        .map(|w| if secret_word(w) { "…" } else { w })
        .collect::<Vec<_>>()
        .join(" ")
        .replace("```", "")
}

pub fn looks_like_correction(text: &str) -> bool {
    let lower = text.trim().replace('\u{2019}', "'").to_lowercase();
    if lower.is_empty()
        || lower.chars().count() > MAX_LONG
        || lower.starts_with('/')
        || lower.starts_with('<')
        || looks_like_paste(text)
    {
        return false;
    }
    let opens = OPENERS.iter().any(|o| {
        lower
            .strip_prefix(o)
            .is_some_and(|rest| !rest.starts_with(|c: char| c.is_alphanumeric()))
    });
    opens || PHRASES.iter().any(|p| lower.contains(p))
}

fn cut(text: &str, max: usize) -> String {
    let text = text.trim();
    if text.chars().count() <= max {
        return text.to_string();
    }
    let mut out: String = text.chars().take(max).collect();
    out.push('…');
    out
}

fn tail(text: &str, max: usize) -> String {
    let text = text.trim();
    let count = text.chars().count();
    if count <= max {
        return text.to_string();
    }
    let kept: String = text.chars().skip(count - max).collect();
    format!("…{kept}")
}

pub fn candidate_id(item: &str, text: &str) -> String {
    sha256_hex(format!("{item}\u{1f}{text}").as_bytes())[..16].to_string()
}

pub fn candidates(session: &str, conversation: &Conversation) -> Vec<Candidate> {
    let mut out = Vec::new();
    let mut after: Option<String> = None;
    for item in &conversation.items {
        match &item.kind {
            ItemKind::Assistant { text } => after = Some(text.clone()),
            ItemKind::Tools(_) => {
                after.get_or_insert_with(String::new);
            }
            ItemKind::User { text, .. } => {
                let Some(reply) = after.take() else {
                    continue;
                };
                if !looks_like_correction(text) {
                    continue;
                }
                out.push(Candidate {
                    id: candidate_id(&item.id, text),
                    session: session.to_string(),
                    at_ms: item.date.map(|d| (d * 1000.0) as i64).unwrap_or(0),
                    said: cut(text, MAX_SAID),
                    after: tail(&redact(&reply), MAX_AFTER),
                });
            }
            _ => {}
        }
    }
    out
}

pub fn prompt(batch: &[Candidate], known: &[String]) -> String {
    let mut lines = vec![
        t::inbox::corrections_prompt_goal().to_string(),
        t::inbox::corrections_prompt_not().to_string(),
        t::inbox::corrections_prompt_reply().to_string(),
    ];
    if !known.is_empty() {
        lines.push(String::new());
        lines.push(t::inbox::corrections_prompt_known().to_string());
        for label in known {
            lines.push(format!("- {label}"));
        }
    }
    lines.push(String::new());
    lines.push(t::inbox::corrections_prompt_messages().to_string());
    let items: Vec<Value> = batch
        .iter()
        .enumerate()
        .map(|(i, c)| json!({"id": i + 1, "agentSaid": c.after, "userSaid": c.said}))
        .collect();
    lines.push(serde_json::to_string_pretty(&items).unwrap_or_default());
    lines.join("\n")
}

fn index_of(id: &Value) -> Option<usize> {
    let n = match id {
        Value::Number(n) => n.as_u64()?,
        Value::String(s) => s.trim().parse().ok()?,
        _ => return None,
    };
    usize::try_from(n).ok()?.checked_sub(1)
}

fn verdict_rows(reply: &str) -> Option<Vec<Value>> {
    let mut empty = None;
    for (at, _) in reply.match_indices('[') {
        let Some(Ok(rows)) = serde_json::Deserializer::from_str(&reply[at..])
            .into_iter::<Vec<Value>>()
            .next()
        else {
            continue;
        };
        if rows.is_empty() {
            empty.get_or_insert(rows);
        } else if rows.iter().all(|r| r.get("id").is_some()) {
            return Some(rows);
        }
    }
    empty
}

pub fn parse_reply(reply: &str, batch: &[Candidate]) -> Result<Vec<Verdict>, String> {
    let rows = verdict_rows(reply)
        .ok_or_else(|| "the classifier's reply has no JSON array of verdicts".to_string())?;
    let mut seen: BTreeSet<usize> = BTreeSet::new();
    let mut out = Vec::new();
    for row in rows {
        let Some(index) = row.get("id").and_then(index_of) else {
            continue;
        };
        let Some(candidate) = batch.get(index) else {
            continue;
        };
        if !seen.insert(index) {
            continue;
        }
        out.push(Verdict {
            id: candidate.id.clone(),
            correction: row.get("correction").and_then(Value::as_bool) == Some(true),
            label: row
                .get("label")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|l| !l.is_empty())
                .map(str::to_string),
        });
    }
    Ok(out)
}

pub fn stem(word: &str) -> String {
    let n = word.chars().count();
    let strip = |end: &str| word[..word.len() - end.len()].to_string();
    if n >= 6 && word.ends_with("ing") {
        strip("ing")
    } else if n >= 5 && word.ends_with("ed") {
        strip("ed")
    } else if n >= 5
        && ["sses", "shes", "ches", "xes", "zes"]
            .iter()
            .any(|e| word.ends_with(e))
    {
        strip("es")
    } else if n >= 4 && word.ends_with('s') && !word.ends_with("ss") {
        strip("s")
    } else {
        word.to_string()
    }
}

pub fn label_words(label: &str) -> Vec<String> {
    let mut words: Vec<String> = Vec::new();
    for word in label
        .to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty() && !STOP_WORDS.contains(w))
        .map(stem)
    {
        if words.len() >= MAX_WORDS {
            break;
        }
        if !words.contains(&word) {
            words.push(word);
        }
    }
    words.sort();
    words
}

pub fn print_of(label: &str) -> Option<Print> {
    let words = label_words(label);
    if words.is_empty() {
        return None;
    }
    let mut key = format!("{PREFIX}{}", words.join("-"));
    if key.len() > MAX_KEY {
        let mut at = MAX_KEY;
        while !key.is_char_boundary(at) {
            at -= 1;
        }
        key.truncate(at);
    }
    Some(Print {
        key,
        kind: Kind::Other,
        coded: false,
    })
}

pub fn label_of(fingerprint: &str) -> Option<String> {
    fingerprint
        .strip_prefix(PREFIX)
        .map(|rest| rest.replace('-', " "))
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct ProjectState {
    #[serde(default)]
    pub on: bool,
    #[serde(default)]
    pub day: i64,
    #[serde(default)]
    pub read_today: usize,
    #[serde(default)]
    pub found: usize,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_scan_ms: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_error: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub seen: Vec<String>,
}

pub fn day_of(now_ms: i64) -> i64 {
    now_ms.div_euclid(DAY_MS)
}

impl ProjectState {
    pub fn read_on(&self, day: i64) -> usize {
        if self.day == day {
            self.read_today
        } else {
            0
        }
    }

    pub fn json(&self, project: &str, now_ms: i64) -> Value {
        json!({
            "path": project,
            "on": self.on,
            "readToday": self.read_on(day_of(now_ms)),
            "cap": DAILY_CAP,
            "batch": BATCH,
            "role": ROLE,
            "found": self.found,
            "lastScanMs": self.last_scan_ms,
            "lastError": self.last_error.as_deref().map(code_of),
        })
    }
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

    fn guard(&self) -> std::sync::MutexGuard<'_, ()> {
        LOCK.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn load(&self) -> Result<BTreeMap<String, ProjectState>, String> {
        let bytes = match std::fs::read(&self.path) {
            Ok(bytes) => bytes,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(BTreeMap::new()),
            Err(e) => return Err(e.to_string()),
        };
        serde_json::from_slice(&bytes)
            .map_err(|e| format!("{} does not parse, left as it is: {e}", self.path.display()))
    }

    fn write(&self, all: &BTreeMap<String, ProjectState>) -> Result<(), String> {
        let dir = self
            .path
            .parent()
            .ok_or_else(|| "no folder for the corrections file".to_string())?;
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
        let text = serde_json::to_vec_pretty(all).map_err(|e| e.to_string())?;
        let tmp = self.path.with_extension("json.tmp");
        std::fs::write(&tmp, text).map_err(|e| e.to_string())?;
        std::fs::rename(&tmp, &self.path).map_err(|e| e.to_string())
    }

    pub fn all(&self) -> BTreeMap<String, ProjectState> {
        let _held = self.guard();
        self.load().unwrap_or_default()
    }

    pub fn get(&self, project: &str) -> ProjectState {
        self.all().remove(project).unwrap_or_default()
    }

    pub fn update<F>(&self, project: &str, change: F) -> Result<ProjectState, String>
    where
        F: FnOnce(&mut ProjectState),
    {
        let _held = self.guard();
        let mut all = self.load()?;
        let state = all.entry(project.to_string()).or_default();
        change(state);
        let out = state.clone();
        self.write(&all)?;
        Ok(out)
    }

    pub fn set_on(&self, project: &str, on: bool) -> Result<ProjectState, String> {
        self.update(project, |s| s.on = on)
    }
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Scanned {
    pub read: usize,
    pub found: usize,
    pub raised: Vec<Row>,
    pub error: Option<String>,
}

pub struct Scan<'a> {
    pub store: &'a Store,
    pub ledger: &'a Ledger,
    pub classifier: &'a dyn Classifier,
    pub chats: &'a dyn Chats,
    pub now_ms: i64,
}

impl Scan<'_> {
    fn pending(&self, project: &str, state: &ProjectState, room: usize) -> Vec<Candidate> {
        let since = self.now_ms - WINDOW_DAYS * DAY_MS;
        let seen: BTreeSet<&str> = state.seen.iter().map(String::as_str).collect();
        let mut ids: BTreeSet<String> = BTreeSet::new();
        let mut found: Vec<Candidate> = self
            .chats
            .sessions(project)
            .iter()
            .flat_map(|(session, chat)| candidates(session, chat))
            .filter(|c| c.at_ms > 0 && c.at_ms > since && c.at_ms <= self.now_ms)
            .filter(|c| !seen.contains(c.id.as_str()))
            .filter(|c| ids.insert(c.id.clone()))
            .collect();
        found.sort_by_key(|c| std::cmp::Reverse(c.at_ms));
        found.truncate(room);
        found
    }

    fn hit(&self, candidate: &Candidate) -> Hit {
        let at_ms = if candidate.at_ms > 0 && candidate.at_ms <= self.now_ms {
            candidate.at_ms
        } else {
            self.now_ms
        };
        Hit {
            at_ms,
            session: candidate.session.clone(),
            source: Source::Correction,
            example: Example::default(),
        }
    }

    pub fn project(&self, project: &str, ledger_key: &str) -> Scanned {
        let state = self.store.get(project);
        if !state.on {
            return Scanned::default();
        }
        let day = day_of(self.now_ms);
        let room = DAILY_CAP.saturating_sub(state.read_on(day));
        if room == 0 {
            return Scanned::default();
        }
        let pending = self.pending(project, &state, room);
        let mut known: Vec<String> = self
            .ledger
            .rows(Some(ledger_key))
            .iter()
            .filter_map(|r| label_of(&r.fingerprint))
            .collect();
        let mut out = Scanned::default();
        let mut done: Vec<String> = Vec::new();
        for batch in pending.chunks(BATCH) {
            if !self.store.get(project).on {
                return out;
            }
            out.read += batch.len();
            let verdicts = match self.classifier.classify(project, batch, &known) {
                Ok(verdicts) => verdicts,
                Err(e) => {
                    out.error = Some(code_of(&e));
                    break;
                }
            };
            done.extend(
                verdicts
                    .iter()
                    .filter(|v| batch.iter().any(|c| c.id == v.id))
                    .map(|v| v.id.clone()),
            );
            for verdict in verdicts.iter().filter(|v| v.correction) {
                let Some(candidate) = batch.iter().find(|c| c.id == verdict.id) else {
                    continue;
                };
                let Some(print) = verdict.label.as_deref().and_then(print_of) else {
                    continue;
                };
                match self
                    .ledger
                    .record(ledger_key, &print, self.hit(candidate), self.now_ms)
                {
                    Ok(raised) => {
                        out.found += 1;
                        out.raised.extend(raised);
                    }
                    Err(_) => out.error = Some(LEDGER_FAILED.to_string()),
                }
                if let Some(label) = label_of(&print.key).filter(|l| !known.contains(l)) {
                    known.push(label);
                }
            }
        }
        if out.read == 0 && out.error.is_none() {
            return out;
        }
        let saved = self.store.update(project, |s| {
            if s.day != day {
                s.day = day;
                s.read_today = 0;
            }
            s.read_today += out.read;
            s.found += out.found;
            s.last_scan_ms = Some(self.now_ms);
            s.last_error = out.error.clone();
            s.seen.extend(done);
            if s.seen.len() > MAX_SEEN {
                let extra = s.seen.len() - MAX_SEEN;
                s.seen.drain(..extra);
            }
        });
        if saved.is_err() {
            out.error.get_or_insert(STORE_FAILED.to_string());
        }
        out
    }
}

#[cfg(test)]
#[path = "corrections_tests.rs"]
mod corrections_tests;
