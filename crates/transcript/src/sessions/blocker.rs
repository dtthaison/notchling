use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BlockerKind {
    McpApproval,
    TrustFolder,
    Login,
    Other,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Blocker {
    pub kind: BlockerKind,
    pub text: String,
    pub attach: String,
}

const ATTACH_WORDS: &str = "attach to respond";

impl Blocker {
    pub fn of_job(detail: &str, job: &str) -> Option<Blocker> {
        let question = question_of(detail)?;
        let lower = question.to_lowercase();
        let (kind, text) = if lower.contains("mcp server") {
            (BlockerKind::McpApproval, mcp_text(&question))
        } else if lower.contains("trust") {
            (BlockerKind::TrustFolder, question)
        } else if ["/login", "sign in", "log in", "login"]
            .iter()
            .any(|word| lower.contains(word))
        {
            (BlockerKind::Login, question)
        } else {
            (BlockerKind::Other, question)
        };
        Some(Blocker {
            kind,
            text,
            attach: format!("claude attach {job}"),
        })
    }
}

fn question_of(detail: &str) -> Option<String> {
    let trimmed = detail.trim().trim_end_matches('.').trim_end();
    let cut = trimmed.len().checked_sub(ATTACH_WORDS.len())?;
    if !trimmed.is_char_boundary(cut) || !trimmed[cut..].eq_ignore_ascii_case(ATTACH_WORDS) {
        return None;
    }
    let before = trimmed[..cut].trim_end();
    let question = before.strip_suffix(['—', '–', '-'])?.trim_end();
    (!question.is_empty()).then(|| question.to_owned())
}

fn mcp_text(question: &str) -> String {
    let names: Vec<&str> = match (question.rfind('('), question.rfind(')')) {
        (Some(open), Some(close)) if open < close => question[open + 1..close]
            .split(',')
            .map(str::trim)
            .filter(|name| !name.is_empty())
            .collect(),
        _ => Vec::new(),
    };
    match names.as_slice() {
        [] => question.to_owned(),
        [one] => format!("new MCP server {one}"),
        many => format!("new MCP servers {}", many.join(", ")),
    }
}
