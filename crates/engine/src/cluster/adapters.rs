use serde::Serialize;

use super::core::{CALL_MS, START_CALL_MS};
use super::id::Tool;
use super::shell_job::CODEX_SECRETS;
use crate::contract::Tool as RowTool;
use crate::versions::Tool as VersionTool;

pub const AGENT_RUN: &str = "agent.run";
pub const SHELL_ROW: &str = "shell:";
pub const AGENT_SECRETS: &str = "Notchling Agent jobs on another machine take no secrets";
pub const NO_ENDPOINT: &str = "A Notchling Agent job needs an endpoint name";
pub const LOGIN_SENT: &str = "Sent from the vault entry claude-worker";
pub const LOGIN_ON_WORKER: &str = "Not sent; log in on the worker";
pub const ENDPOINT_ON_WORKER: &str = "Not sent; add the endpoint on the worker";
const BARE_ROW: RowTool = RowTool::Claude;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum LoginHandOff {
    Sent,
    NotSent,
    NoLogin,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Fence {
    Hook,
    Interrupt,
    NotMain,
}

#[derive(Debug)]
pub struct Adapter {
    pub tool: Tool,
    pub name: &'static str,
    pub title: &'static str,
    pub row: Option<RowTool>,
    pub version: Option<VersionTool>,
    pub op: &'static str,
    pub folder: &'static str,
    pub start_ms: u64,
    pub session_key: &'static str,
    pub no_secrets: Option<&'static str>,
    pub login: LoginHandOff,
    pub login_note: &'static str,
    pub fence: Fence,
}

pub const ADAPTERS: [Adapter; 5] = [
    Adapter {
        tool: Tool::Claude,
        name: "claude",
        title: "Claude Code",
        row: Some(RowTool::Claude),
        version: Some(VersionTool::Claude),
        op: "session.new",
        folder: "folder",
        start_ms: START_CALL_MS,
        session_key: "session",
        no_secrets: None,
        login: LoginHandOff::Sent,
        login_note: LOGIN_SENT,
        fence: Fence::Hook,
    },
    Adapter {
        tool: Tool::Codex,
        name: "codex",
        title: "Codex",
        row: Some(RowTool::Codex),
        version: Some(VersionTool::Codex),
        op: "codex.send",
        folder: "draft_folder",
        start_ms: CALL_MS,
        session_key: "id",
        no_secrets: Some(CODEX_SECRETS),
        login: LoginHandOff::NotSent,
        login_note: LOGIN_ON_WORKER,
        fence: Fence::Interrupt,
    },
    Adapter {
        tool: Tool::Agy,
        name: "agy",
        title: "Antigravity",
        row: Some(RowTool::Antigravity),
        version: Some(VersionTool::Agy),
        op: "agy.send",
        folder: "draft_folder",
        start_ms: CALL_MS,
        session_key: "session",
        no_secrets: None,
        login: LoginHandOff::NotSent,
        login_note: LOGIN_ON_WORKER,
        fence: Fence::NotMain,
    },
    Adapter {
        tool: Tool::Shell,
        name: "shell",
        title: "Shell",
        row: None,
        version: None,
        op: "shell.run",
        folder: "cwd",
        start_ms: CALL_MS,
        session_key: "session",
        no_secrets: None,
        login: LoginHandOff::NoLogin,
        login_note: "",
        fence: Fence::NotMain,
    },
    Adapter {
        tool: Tool::Agent,
        name: "agent",
        title: "Notchling Agent",
        row: Some(RowTool::Notchling),
        version: None,
        op: AGENT_RUN,
        folder: "folder",
        start_ms: CALL_MS,
        session_key: "session",
        no_secrets: Some(AGENT_SECRETS),
        login: LoginHandOff::NotSent,
        login_note: ENDPOINT_ON_WORKER,
        fence: Fence::NotMain,
    },
];

pub fn adapter(tool: Tool) -> &'static Adapter {
    &ADAPTERS[tool as usize]
}

impl Adapter {
    pub fn row_name(&self) -> &'static str {
        self.row.map_or(self.name, RowTool::name)
    }

    pub fn may_be_main(&self) -> bool {
        self.fence != Fence::NotMain
    }
}

pub fn parse(name: &str) -> Option<Tool> {
    let name = name.trim().to_ascii_lowercase();
    let row = RowTool::parse(&name);
    ADAPTERS
        .iter()
        .find(|a| a.name == name || (row.is_some() && a.row == row))
        .map(|a| a.tool)
}

pub fn of_row(id: &str) -> Option<Tool> {
    if id.starts_with(SHELL_ROW) {
        return Some(Tool::Shell);
    }
    let bare = !id.is_empty() && !id.contains(':') && !id.contains('/');
    let row = RowTool::of_row(id).or(bare.then_some(BARE_ROW))?;
    ADAPTERS
        .iter()
        .find(|a| a.row == Some(row))
        .map(|a| a.tool)
}

pub fn row_tool(row_tool: Option<&str>, id: &str) -> Option<Tool> {
    match row_tool {
        Some(name) => parse(name),
        None => of_row(id),
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct LoginLine {
    pub tool: &'static str,
    pub title: &'static str,
    pub hand_off: LoginHandOff,
    pub note: &'static str,
}

pub fn login_lines() -> Vec<LoginLine> {
    ADAPTERS
        .iter()
        .filter(|a| a.login != LoginHandOff::NoLogin)
        .map(|a| LoginLine {
            tool: a.name,
            title: a.title,
            hand_off: a.login,
            note: a.login_note,
        })
        .collect()
}

pub fn sends_login(tool: Tool) -> bool {
    adapter(tool).login == LoginHandOff::Sent
}
