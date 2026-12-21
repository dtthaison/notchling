use regex::Regex;
use std::sync::OnceLock;

pub const BRIEF_MAX_WORDS: usize = 200;
pub const BRIEF_MAX_ITEMS: usize = 5;
pub const MAX_RETRIES: u32 = 2;
pub const CHECKED_SKILLS: &[&str] = &["morning-brief"];

pub fn checked_skill(skill: &str) -> bool {
    CHECKED_SKILLS.contains(&skill)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CheckIssue {
    Empty,
    TooLong { words: usize },
    TooManyItems { items: usize },
    Placeholder(String),
    UnreadLink(String),
    BadLink(String),
}

impl CheckIssue {
    pub fn code(&self) -> &'static str {
        match self {
            CheckIssue::Empty => "brief_empty",
            CheckIssue::TooLong { .. } => "brief_too_long",
            CheckIssue::TooManyItems { .. } => "brief_too_many_items",
            CheckIssue::Placeholder(_) => "brief_placeholder",
            CheckIssue::UnreadLink(_) => "brief_unread_link",
            CheckIssue::BadLink(_) => "brief_bad_link",
        }
    }

    pub fn line(&self) -> String {
        match self {
            CheckIssue::Empty => "The brief is empty.".into(),
            CheckIssue::TooLong { words } => {
                format!("The brief has {words} words; keep it under {BRIEF_MAX_WORDS}.")
            }
            CheckIssue::TooManyItems { items } => {
                format!("The brief has {items} items; keep at most {BRIEF_MAX_ITEMS}.")
            }
            CheckIssue::Placeholder(p) => format!("Fill in or remove the placeholder {p}."),
            CheckIssue::UnreadLink(u) => format!("{u} was not fetched in this run; remove it."),
            CheckIssue::BadLink(u) => format!("{u} is not an https link."),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Verdict {
    Pass,
    Again { attempt: u32 },
    EndWithIssues,
}

fn links() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"\b[a-zA-Z][a-zA-Z0-9+.-]*://[^\s)\]>]+").expect("links"))
}

fn placeholders() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"(?i)(\{\{[^}]*\}\}|\[(?:link|url|todo|tbd|name|date)\]|<(?:link|url|todo|tbd|name|date)>|\bTODO\b|\bTBD\b|\blorem ipsum\b|\bXXX\b)")
            .expect("placeholders")
    })
}

fn trim_link(u: &str) -> &str {
    u.trim_end_matches(['.', ',', ';', ':', '!', '?', '"', '\''])
}

fn same_link(a: &str, b: &str) -> bool {
    let norm = |s: &str| trim_link(s).trim_end_matches('/').to_ascii_lowercase();
    norm(a) == norm(b)
}

fn is_item(line: &str) -> bool {
    let t = line.trim_start();
    if t.starts_with("- ") || t.starts_with("* ") || t.starts_with("• ") {
        return true;
    }
    let digits = t.chars().take_while(char::is_ascii_digit).count();
    digits > 0 && (t[digits..].starts_with(". ") || t[digits..].starts_with(") "))
}

pub fn check_brief(text: &str, fetched: &[String]) -> Vec<CheckIssue> {
    let mut out = Vec::new();
    if text.trim().is_empty() {
        return vec![CheckIssue::Empty];
    }
    let words = text.split_whitespace().count();
    if words > BRIEF_MAX_WORDS {
        out.push(CheckIssue::TooLong { words });
    }
    let items = text.lines().filter(|l| is_item(l)).count();
    if items > BRIEF_MAX_ITEMS {
        out.push(CheckIssue::TooManyItems { items });
    }
    for m in placeholders().find_iter(text) {
        out.push(CheckIssue::Placeholder(m.as_str().to_string()));
    }
    for m in links().find_iter(text) {
        let link = trim_link(m.as_str());
        if !link.to_ascii_lowercase().starts_with("https://") {
            out.push(CheckIssue::BadLink(link.to_string()));
        } else if !fetched.iter().any(|f| same_link(f, link)) {
            out.push(CheckIssue::UnreadLink(link.to_string()));
        }
    }
    out
}

pub fn brief_issues(text: &str, read: &[String], links_known: bool) -> Vec<CheckIssue> {
    check_brief(text, read)
        .into_iter()
        .filter(|i| links_known || !matches!(i, CheckIssue::UnreadLink(_)))
        .collect()
}

pub fn verdict(issues: &[CheckIssue], attempt: u32) -> Verdict {
    if issues.is_empty() {
        Verdict::Pass
    } else if attempt < MAX_RETRIES {
        Verdict::Again {
            attempt: attempt + 1,
        }
    } else {
        Verdict::EndWithIssues
    }
}

pub fn feedback(issues: &[CheckIssue]) -> String {
    issues
        .iter()
        .map(|i| format!("- {}", i.line()))
        .collect::<Vec<_>>()
        .join("\n")
}

const FETCH_TOOLS: [&str; 2] = ["WebFetch", "web_fetch"];

fn fetches(v: &serde_json::Value, out: &mut Vec<String>) {
    match v {
        serde_json::Value::Object(map) => {
            let named = map
                .get("name")
                .and_then(serde_json::Value::as_str)
                .is_some_and(|n| FETCH_TOOLS.contains(&n));
            let used = map.get("type").and_then(serde_json::Value::as_str) == Some("tool_use");
            if used && named {
                if let Some(url) = map
                    .get("input")
                    .and_then(|i| i.get("url"))
                    .and_then(serde_json::Value::as_str)
                {
                    out.push(url.to_string());
                }
            }
            map.values().for_each(|x| fetches(x, out));
        }
        serde_json::Value::Array(items) => items.iter().for_each(|x| fetches(x, out)),
        _ => {}
    }
}

pub fn fetched_in(transcript: &str) -> Vec<String> {
    let mut out = Vec::new();
    for line in transcript.lines() {
        if let Ok(v) = serde_json::from_str::<serde_json::Value>(line) {
            fetches(&v, &mut out);
        }
    }
    out.sort();
    out.dedup();
    out
}

pub trait Attempt {
    fn reply(&self) -> &str;
    fn read(&self) -> &[String];
    fn links_known(&self) -> bool;
    fn stopped(&self) -> bool;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ending {
    Stopped,
    Unchecked,
    Pass,
    Issues,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Checked<A> {
    pub last: A,
    pub ending: Ending,
    pub issues: Vec<CheckIssue>,
    pub attempts: u32,
}

pub fn run_checked<A: Attempt>(
    base: &str,
    checked: bool,
    try_once: &mut dyn FnMut(&str) -> A,
) -> Checked<A> {
    let mut prompt = base.to_string();
    let mut attempt = 0u32;
    loop {
        let last = try_once(&prompt);
        let attempts = attempt + 1;
        if last.stopped() {
            return Checked {
                last,
                ending: Ending::Stopped,
                issues: Vec::new(),
                attempts,
            };
        }
        let issues = brief_issues(last.reply(), last.read(), last.links_known());
        if !checked {
            return Checked {
                last,
                ending: Ending::Unchecked,
                issues,
                attempts,
            };
        }
        match verdict(&issues, attempt) {
            Verdict::Pass => {
                return Checked {
                    last,
                    ending: Ending::Pass,
                    issues: Vec::new(),
                    attempts,
                }
            }
            Verdict::EndWithIssues => {
                return Checked {
                    last,
                    ending: Ending::Issues,
                    issues,
                    attempts,
                }
            }
            Verdict::Again { .. } => {
                attempt += 1;
                prompt = format!("{base}\n\n{}", feedback(&issues));
            }
        }
    }
}
