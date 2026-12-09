use crate::search::{claude_line, codex_line, SessionRole, TranscriptLine};
use std::fs::File;
use std::io::{BufRead, BufReader, Read, Seek, SeekFrom};
use std::path::Path;

const HEAD_BYTES: u64 = 256 * 1024;
const TAIL_BYTES: u64 = 512 * 1024;
const PROMPT_CHARS: usize = 6000;
const SAID_CHARS: usize = 1500;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tool {
    Claude,
    Codex,
    Antigravity,
}

impl Tool {
    pub fn of_row(tool: &str) -> Option<Tool> {
        match tool {
            "claude" => Some(Tool::Claude),
            "codex" => Some(Tool::Codex),
            "antigravity" => Some(Tool::Antigravity),
            _ => None,
        }
    }

    pub fn word(self) -> &'static str {
        match self {
            Tool::Claude => "claude",
            Tool::Codex => "codex",
            Tool::Antigravity => "antigravity",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Wish<'a> {
    pub tool: Option<Tool>,
    pub account: Option<&'a str>,
    pub model: Option<&'a str>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Resume,
    Handoff(Tool),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refusal {
    NothingChosen,
    NotBuilt,
    NoHandoff,
}

impl Refusal {
    pub fn message(self) -> &'static str {
        match self {
            Refusal::NothingChosen => "Choose an account, a model or a tool to continue on.",
            Refusal::NotBuilt => {
                "Continuing there isn't built yet: only Claude Code sessions resume on another account or model, and only a Claude Code session can start from a handoff."
            }
            Refusal::NoHandoff => "Only a Claude Code or Codex session can hand its work over.",
        }
    }
}

pub fn mode(from: Tool, wish: &Wish) -> Result<Mode, Refusal> {
    if wish.tool.is_none() && wish.account.is_none() && wish.model.is_none() {
        return Err(Refusal::NothingChosen);
    }
    let to = wish.tool.unwrap_or(from);
    if to == from {
        return match from {
            Tool::Claude => Ok(Mode::Resume),
            _ => Err(Refusal::NotBuilt),
        };
    }
    if !matches!(from, Tool::Claude | Tool::Codex) {
        return Err(Refusal::NoHandoff);
    }
    match to {
        Tool::Claude => Ok(Mode::Handoff(to)),
        _ => Err(Refusal::NotBuilt),
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Gist {
    pub first_prompt: Option<String>,
    pub last_reply: Option<String>,
}

fn line_of(tool: Tool, bytes: &[u8]) -> Option<TranscriptLine> {
    match tool {
        Tool::Codex => codex_line(bytes),
        _ => claude_line(bytes),
    }
}

fn first_user(tool: Tool, file: &mut File) -> Option<String> {
    file.seek(SeekFrom::Start(0)).ok()?;
    let mut reader = BufReader::new(file.take(HEAD_BYTES));
    let mut line = Vec::new();
    loop {
        line.clear();
        if reader.read_until(b'\n', &mut line).ok()? == 0 {
            return None;
        }
        if let Some(TranscriptLine::Message {
            role: SessionRole::User,
            text,
            ..
        }) = line_of(tool, &line)
        {
            return Some(text);
        }
    }
}

fn last_assistant(tool: Tool, file: &mut File) -> Option<String> {
    let size = file.metadata().ok()?.len();
    let start = size.saturating_sub(TAIL_BYTES);
    file.seek(SeekFrom::Start(start)).ok()?;
    let mut reader = BufReader::new(file);
    let mut line = Vec::new();
    if start > 0 {
        reader.read_until(b'\n', &mut line).ok()?;
    }
    let mut found = None;
    loop {
        line.clear();
        if reader.read_until(b'\n', &mut line).ok()? == 0 {
            return found;
        }
        if let Some(TranscriptLine::Message {
            role: SessionRole::Assistant,
            text,
            ..
        }) = line_of(tool, &line)
        {
            found = Some(text);
        }
    }
}

pub fn gist(tool: Tool, path: &Path) -> Gist {
    let Ok(mut file) = File::open(path) else {
        return Gist::default();
    };
    Gist {
        first_prompt: first_user(tool, &mut file),
        last_reply: last_assistant(tool, &mut file),
    }
}

fn head(text: &str, max: usize) -> &str {
    match text.char_indices().nth(max) {
        Some((end, _)) => &text[..end],
        None => text,
    }
}

fn tail(text: &str, max: usize) -> &str {
    let count = text.chars().count();
    if count <= max {
        return text;
    }
    let skip = text
        .char_indices()
        .nth(count - max)
        .map_or(0, |(index, _)| index);
    &text[skip..]
}

pub fn handoff(gist: &Gist) -> String {
    let mut text = String::new();
    if let Some(prompt) = gist.first_prompt.as_deref().map(str::trim) {
        text.push_str(head(prompt, PROMPT_CHARS));
        text.push_str("\n\n");
    }
    text.push_str(notchling_locale::delegate::continue_handoff());
    if let Some(said) = gist
        .last_reply
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        text.push_str("\n\n");
        text.push_str(&notchling_locale::delegate::continue_said(tail(
            said, SAID_CHARS,
        )));
    }
    text
}

#[cfg(test)]
#[path = "continue_on_tests.rs"]
mod tests;
