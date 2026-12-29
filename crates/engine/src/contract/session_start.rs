use serde_json::Value;

use super::antigravity::start::AntigravityStart;
use super::claude::start::ClaudeStart;
use super::codex::start::CodexStart;
use super::notchling::start::NotchlingStart;
use super::Tool;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Part {
    Message,
    Model,
    Effort,
    Mode,
    Endpoint,
    Terminal,
    Account,
}

impl Part {
    pub const ALL: [Part; 7] = [
        Part::Message,
        Part::Model,
        Part::Effort,
        Part::Mode,
        Part::Endpoint,
        Part::Terminal,
        Part::Account,
    ];

    pub fn key(self) -> &'static str {
        match self {
            Part::Message => "message",
            Part::Model => "model",
            Part::Effort => "effort",
            Part::Mode => "mode",
            Part::Endpoint => "endpoint",
            Part::Terminal => "terminal",
            Part::Account => "account",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Takes {
    Needs(&'static str),
    May,
    No(&'static str),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FolderTrust {
    NotAsked,
    Told,
    GivenOnYes,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Models {
    Aliases,
    Listed,
    OfEndpoint,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Asks {
    BeforeActing,
    ReviewerDecides,
    Never,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Network {
    Open,
    WhenAllowed,
    ReadsWhenAllowed,
    Closed,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Ready {
    pub network: Network,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Start {
    pub folder: String,
    pub message: Option<String>,
    pub model: Option<String>,
    pub effort: Option<String>,
    pub mode: Option<String>,
    pub endpoint: Option<String>,
    pub terminal: bool,
    pub account: Option<String>,
    pub trusts: bool,
}

impl Start {
    pub fn of(change: &Value) -> Start {
        let text = |key: &str| change[key].as_str().map(str::to_string);
        let on = |key: &str| change[key].as_bool() == Some(true);
        Start {
            folder: text("folder").unwrap_or_default(),
            message: text("message"),
            model: text("model"),
            effort: text("effort"),
            mode: text("mode"),
            endpoint: text("endpoint"),
            terminal: on("terminal"),
            account: text("account"),
            trusts: on("trusts"),
        }
    }

    pub fn has(&self, part: Part) -> bool {
        match part {
            Part::Message => self.message.is_some(),
            Part::Model => self.model.is_some(),
            Part::Effort => self.effort.is_some(),
            Part::Mode => self.mode.is_some(),
            Part::Endpoint => self.endpoint.is_some(),
            Part::Terminal => self.terminal,
            Part::Account => self.account.is_some(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Started {
    pub session: Option<String>,
    pub message_queued: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum StartError {
    Usage(&'static str),
    Host(Value),
    NoSession,
}

pub trait StartHost {
    fn run(&self, op: &str, args: &Value) -> Result<Value, StartError>;
}

pub trait Starter: Sync {
    fn takes(&self, part: Part) -> Takes;

    fn models(&self) -> Models;

    fn folder_trust(&self) -> FolderTrust;

    fn starts_slowly(&self) -> bool;

    fn asks(&self, start: &Start) -> Asks;

    fn check(&self, start: &Start, host: &dyn StartHost) -> Result<Ready, StartError>;

    fn start(&self, start: &Start, host: &dyn StartHost) -> Result<Started, StartError>;
}

pub fn of(tool: Tool) -> &'static dyn Starter {
    match tool {
        Tool::Claude => &ClaudeStart,
        Tool::Codex => &CodexStart,
        Tool::Antigravity => &AntigravityStart,
        Tool::Notchling => &NotchlingStart,
    }
}

pub fn misfit(starter: &dyn Starter, start: &Start) -> Option<&'static str> {
    Part::ALL
        .into_iter()
        .find_map(|part| match (starter.takes(part), start.has(part)) {
            (Takes::No(why), true) | (Takes::Needs(why), false) => Some(why),
            _ => None,
        })
}

pub fn text_at(answer: &Value, key: &str) -> Result<String, StartError> {
    answer[key]
        .as_str()
        .filter(|id| !id.is_empty())
        .map(str::to_string)
        .ok_or(StartError::NoSession)
}

#[cfg(test)]
#[path = "session_start_tests.rs"]
mod tests;
