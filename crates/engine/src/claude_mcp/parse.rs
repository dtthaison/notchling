use super::spec::{Kind, Scope};
use serde::Serialize;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum State {
    Connected,
    NeedsSignIn,
    PendingApproval,
    Failed,
    NotChecked,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Row {
    pub name: String,
    pub scope: Option<Scope>,
    pub kind: Kind,
    pub target: String,
    pub state: State,
    pub reason: String,
}

fn plain(status: &str) -> String {
    status
        .trim()
        .trim_start_matches(|c: char| !c.is_alphanumeric())
        .trim()
        .to_string()
}

fn state_of(status: &str) -> (State, String) {
    let words = plain(status);
    let lower = words.to_lowercase();
    let state = if lower.starts_with("connected") {
        State::Connected
    } else if lower.contains("needs auth") || lower.contains("sign in") || lower.contains("sign-in")
    {
        State::NeedsSignIn
    } else if lower.contains("pending") {
        State::PendingApproval
    } else if lower.contains("not checked") {
        State::NotChecked
    } else {
        State::Failed
    };
    let reason = if state == State::Connected {
        String::new()
    } else {
        words
    };
    (state, reason)
}

pub fn parse_list(output: &str) -> Vec<Row> {
    let mut rows = Vec::new();
    for line in output.lines() {
        let line = line.trim();
        let Some((name, rest)) = line.split_once(": ") else {
            continue;
        };
        let Some((target, status)) = rest.rsplit_once(" - ") else {
            continue;
        };
        if name.is_empty() || name.starts_with("Checking") {
            continue;
        }
        let (target, kind) = match target.rsplit_once(" (") {
            Some((t, "HTTP)")) => (t, Kind::Http),
            Some((t, "SSE)")) => (t, Kind::Sse),
            _ => (target, Kind::Stdio),
        };
        let (state, reason) = state_of(status);
        rows.push(Row {
            name: name.to_string(),
            scope: None,
            kind,
            target: target.to_string(),
            state,
            reason,
        });
    }
    rows
}

pub fn parse_get(output: &str) -> Option<Row> {
    let mut lines = output.lines();
    let name = lines.next()?.trim().strip_suffix(':')?.to_string();
    if name.is_empty() || name.contains(' ') && name.contains(": ") {
        return None;
    }
    let mut row = Row {
        name,
        scope: None,
        kind: Kind::Stdio,
        target: String::new(),
        state: State::NotChecked,
        reason: String::new(),
    };
    for line in lines {
        let Some((key, value)) = line.trim().split_once(": ") else {
            continue;
        };
        match key {
            "Scope" => {
                let lower = value.to_lowercase();
                row.scope = if lower.starts_with("local") {
                    Some(Scope::Local)
                } else if lower.starts_with("user") {
                    Some(Scope::User)
                } else if lower.starts_with("project") {
                    Some(Scope::Project)
                } else {
                    None
                };
            }
            "Status" => {
                let (state, reason) = state_of(value);
                row.state = state;
                row.reason = reason;
            }
            "Type" => {
                row.kind = match value.trim() {
                    "http" => Kind::Http,
                    "sse" => Kind::Sse,
                    _ => Kind::Stdio,
                }
            }
            "URL" | "Command" => row.target = value.trim().to_string(),
            _ => {}
        }
    }
    Some(row)
}

pub fn strip_terminal(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\u{1b}' => match chars.next() {
                Some('[') => {
                    for n in chars.by_ref() {
                        if ('\u{40}'..='\u{7e}').contains(&n) {
                            break;
                        }
                    }
                }
                Some(']') => {
                    while let Some(n) = chars.next() {
                        if n == '\u{7}' {
                            break;
                        }
                        if n == '\u{1b}' {
                            chars.next();
                            break;
                        }
                    }
                }
                _ => {}
            },
            '\r' => out.push('\n'),
            c if c.is_control() && c != '\n' && c != '\t' => {}
            c => out.push(c),
        }
    }
    out
}

fn unescape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find('&') {
        out.push_str(&rest[..at]);
        rest = &rest[at..];
        let Some(end) = rest.find(';').filter(|e| *e <= 10) else {
            out.push('&');
            rest = &rest[1..];
            continue;
        };
        let entity = &rest[1..end];
        let decoded = match entity {
            "amp" => Some('&'),
            "lt" => Some('<'),
            "gt" => Some('>'),
            "quot" => Some('"'),
            "apos" => Some('\''),
            e if e.starts_with("#x") || e.starts_with("#X") => u32::from_str_radix(&e[2..], 16)
                .ok()
                .and_then(char::from_u32),
            e if e.starts_with('#') => e[1..].parse::<u32>().ok().and_then(char::from_u32),
            _ => None,
        };
        match decoded {
            Some(c) => {
                out.push(c);
                rest = &rest[end + 1..];
            }
            None => {
                out.push('&');
                rest = &rest[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

pub fn login_url(output: &str) -> Option<String> {
    let clean = strip_terminal(output);
    let start = clean.find("https://")?;
    let token: String = clean[start..]
        .chars()
        .take_while(|c| !c.is_whitespace() && !matches!(c, '<' | '>' | '"' | '\''))
        .collect();
    if start + token.len() >= clean.len() {
        return None;
    }
    let url = unescape(&token);
    let url = url.trim_end_matches(['.', ',', ')', ']']);
    (url.starts_with("https://")
        && url.len() > "https://".len()
        && !url.chars().any(|c| c.is_control() || c.is_whitespace()))
    .then(|| url.to_string())
}
