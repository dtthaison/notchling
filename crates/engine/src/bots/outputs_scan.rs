use regex::{Captures, Regex};
use std::sync::OnceLock;

pub const MASK: &str = "[masked]";
pub const JSON_CAP: usize = 256 * 1024;
pub const MARKDOWN_CAP: usize = 1024 * 1024;
pub const LOG_CAP: usize = 5 * 1024 * 1024;
pub const MAX_INPUT: usize = 64 * 1024 * 1024;
pub const CUT_MARK: &str = "\n[cut]\n";

pub const JSON_KINDS: [&str; 6] = [
    "spec",
    "verdict",
    "proof",
    "progress",
    "proposals",
    "resume",
];
pub const MARKDOWN_KINDS: [&str; 3] = ["report", "retro", "skill-draft"];
pub const LOG_KINDS: [&str; 1] = ["log"];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Class {
    Json,
    Markdown,
    Log,
}

impl Class {
    pub fn cap(self) -> usize {
        match self {
            Class::Json => JSON_CAP,
            Class::Markdown => MARKDOWN_CAP,
            Class::Log => LOG_CAP,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Class::Json => "json",
            Class::Markdown => "markdown",
            Class::Log => "log",
        }
    }

    pub fn mime(self) -> &'static str {
        match self {
            Class::Json => "application/json",
            Class::Markdown => "text/markdown",
            Class::Log => "text/plain",
        }
    }

    pub fn from_mime(mime: &str) -> Option<Class> {
        match mime {
            "application/json" => Some(Class::Json),
            "text/markdown" => Some(Class::Markdown),
            "text/plain" => Some(Class::Log),
            _ => None,
        }
    }
}

pub fn class_of_kind(kind: &str) -> Option<Class> {
    if JSON_KINDS.contains(&kind) {
        Some(Class::Json)
    } else if MARKDOWN_KINDS.contains(&kind) {
        Some(Class::Markdown)
    } else if LOG_KINDS.contains(&kind) {
        Some(Class::Log)
    } else {
        None
    }
}

const TOKENS: [&str; 11] = [
    r"(?s)-----BEGIN [A-Z0-9 ]*PRIVATE KEY[A-Z0-9 ]*-----.*?(?:-----END [A-Z0-9 ]*PRIVATE KEY[A-Z0-9 ]*-----|\z)",
    r"\bsk-ant-[A-Za-z0-9_-]{16,}",
    r"\bsk-[A-Za-z0-9_-]{20,}",
    r"\bgh[pousr]_[A-Za-z0-9]{20,}",
    r"\bgithub_pat_[A-Za-z0-9_]{20,}",
    r"\bglpat-[A-Za-z0-9_-]{16,}",
    r"\bxox[abprs]-[A-Za-z0-9-]{10,}",
    r"\b(?:AKIA|ASIA)[0-9A-Z]{16}\b",
    r"\bAIza[0-9A-Za-z_-]{30,}",
    r"\bnpm_[A-Za-z0-9]{30,}",
    r"\beyJ[A-Za-z0-9_-]{8,}\.[A-Za-z0-9_-]{8,}\.[A-Za-z0-9_-]{8,}",
];

const BEARER: &str = r"(?i)\bBearer\s+[A-Za-z0-9._~+/=-]{20,}";

const ASSIGNED: &str = r#"(?i)(?P<name>"?[a-z0-9_-]*(?:api[_-]?key|secret|token|passw(?:or)?d|credential|private[_-]?key)[a-z0-9_-]*"?\s*[:=]\s*)(?P<value>"[^"\n]{4,}"|'[^'\n]{4,}'|[^\s"',;{}\[\]]{8,})"#;

struct Table {
    tokens: Vec<Regex>,
    bearer: Option<Regex>,
    assigned: Option<Regex>,
}

fn table() -> &'static Table {
    static CELL: OnceLock<Table> = OnceLock::new();
    CELL.get_or_init(|| Table {
        tokens: TOKENS.iter().filter_map(|p| Regex::new(p).ok()).collect(),
        bearer: Regex::new(BEARER).ok(),
        assigned: Regex::new(ASSIGNED).ok(),
    })
}

fn masked_already(value: &str) -> bool {
    value
        .trim_matches(|c| c == '"' || c == '\'')
        .starts_with("[masked")
}

fn assigned_value(caps: &Captures<'_>, count: &mut u32) -> String {
    let whole = caps.get(0).map_or("", |m| m.as_str());
    let name = caps.name("name").map_or("", |m| m.as_str());
    let value = caps.name("value").map_or("", |m| m.as_str());
    if masked_already(value) {
        return whole.to_string();
    }
    let quote = value.chars().next().filter(|c| *c == '"' || *c == '\'');
    match quote {
        Some(q) => {
            *count += 1;
            format!("{name}{q}{MASK}{q}")
        }
        None => {
            if !value.chars().any(|c| c.is_alphabetic()) {
                return whole.to_string();
            }
            *count += 1;
            format!("{name}{MASK}")
        }
    }
}

pub fn mask(text: &str) -> (String, u32) {
    let table = table();
    let mut out = text.to_string();
    let mut count = 0u32;
    for re in &table.tokens {
        let found = re.find_iter(&out).count();
        if found > 0 {
            count += found as u32;
            out = re.replace_all(&out, MASK).into_owned();
        }
    }
    if let Some(re) = &table.bearer {
        let found = re.find_iter(&out).count();
        if found > 0 {
            count += found as u32;
            out = re.replace_all(&out, format!("Bearer {MASK}")).into_owned();
        }
    }
    if let Some(re) = &table.assigned {
        let mut more = 0u32;
        out = re
            .replace_all(&out, |caps: &Captures<'_>| assigned_value(caps, &mut more))
            .into_owned();
        count += more;
    }
    (out, count)
}

pub fn has_secret(text: &str) -> bool {
    let table = table();
    if table.tokens.iter().any(|re| re.is_match(text))
        || table.bearer.as_ref().is_some_and(|re| re.is_match(text))
    {
        return true;
    }
    table.assigned.as_ref().is_some_and(|re| {
        re.captures_iter(text).any(|caps| {
            caps.name("value").is_some_and(|value| {
                let value = value.as_str();
                value.starts_with(['"', '\'']) && !masked_already(value)
            })
        })
    })
}

pub fn cut_middle(text: &str, cap: usize) -> (String, bool) {
    if text.len() <= cap {
        return (text.to_string(), false);
    }
    let budget = cap.saturating_sub(CUT_MARK.len());
    let mut head = budget / 2;
    while head > 0 && !text.is_char_boundary(head) {
        head -= 1;
    }
    let mut tail = text.len().saturating_sub(budget - budget / 2);
    while tail < text.len() && !text.is_char_boundary(tail) {
        tail += 1;
    }
    let mut out = String::with_capacity(cap);
    out.push_str(&text[..head]);
    out.push_str(CUT_MARK);
    out.push_str(&text[tail..]);
    (out, true)
}

pub fn shape_ok(kind: &str, text: &str) -> bool {
    if !JSON_KINDS.contains(&kind) {
        return true;
    }
    serde_json::from_str::<serde_json::Value>(text).is_ok_and(|v| v.is_object())
}
