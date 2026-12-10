use notchling_local_api::ops;
use notchling_locale as t;
use serde_json::{json, Value};

use crate::acting::Request;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Dot {
    Connected,
    NeedsSignIn,
    Pending,
    Failed,
    Unknown,
}

impl Dot {
    pub fn of(state: &str) -> Dot {
        match state {
            "connected" => Dot::Connected,
            "needs_sign_in" => Dot::NeedsSignIn,
            "pending_approval" => Dot::Pending,
            "failed" => Dot::Failed,
            _ => Dot::Unknown,
        }
    }

    pub fn word(self) -> &'static str {
        match self {
            Dot::Connected => t::chat::mcp_state_connected(),
            Dot::NeedsSignIn => t::chat::mcp_state_needs_sign_in(),
            Dot::Pending => t::chat::mcp_state_pending(),
            Dot::Failed => t::chat::mcp_state_failed(),
            Dot::Unknown => t::chat::mcp_state_unknown(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Line {
    pub name: String,
    pub scope: Option<String>,
    pub summary: String,
    pub dot: Dot,
    pub reason: String,
}

impl Line {
    pub fn can_sign_in(&self) -> bool {
        self.dot == Dot::NeedsSignIn
    }
}

pub fn lines_of(reply: &Value) -> Vec<Line> {
    let text = |row: &Value, key: &str| row[key].as_str().unwrap_or_default().to_owned();
    reply["servers"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|row| Line {
            name: text(row, "name"),
            scope: row["scope"].as_str().map(str::to_owned),
            summary: text(row, "summary"),
            dot: Dot::of(row["state"].as_str().unwrap_or_default()),
            reason: text(row, "reason"),
        })
        .collect()
}

pub fn list_request(folder: &str) -> Request {
    Request {
        op: ops::CLAUDE_MCP_LIST,
        args: json!({"project": folder}),
    }
}

pub fn remove_request(line: &Line, folder: &str) -> Request {
    let mut args = json!({"name": line.name, "project": folder});
    if let Some(scope) = &line.scope {
        args["scope"] = json!(scope);
    }
    Request {
        op: ops::CLAUDE_MCP_REMOVE,
        args,
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Phase {
    #[default]
    Idle,
    Loading,
    Failed,
    Ready,
}

#[derive(Debug, Default)]
pub struct State {
    pub folder: Option<String>,
    pub phase: Phase,
    pub lines: Vec<Line>,
    pub stale: bool,
    pub generation: u64,
}

impl State {
    pub fn wants(&self, folder: Option<&str>) -> bool {
        let Some(folder) = folder else {
            return false;
        };
        if self.folder.as_deref() != Some(folder) {
            return true;
        }
        self.phase != Phase::Loading && self.stale
    }

    pub fn begin(&mut self, folder: &str) -> u64 {
        if self.folder.as_deref() != Some(folder) {
            self.lines.clear();
        }
        self.folder = Some(folder.to_owned());
        self.phase = Phase::Loading;
        self.stale = false;
        self.generation += 1;
        self.generation
    }

    pub fn arrived(&mut self, folder: &str, generation: u64, reply: Result<Value, String>) {
        if self.folder.as_deref() != Some(folder) || self.generation != generation {
            return;
        }
        match reply {
            Ok(reply) => {
                self.lines = lines_of(&reply);
                self.phase = Phase::Ready;
            }
            Err(_) => {
                self.lines.clear();
                self.phase = Phase::Failed;
            }
        }
    }

    pub fn owned(&self, folder: Option<&str>, name: &str, scope: Option<&str>) -> Option<Line> {
        let folder = folder?;
        let shown = matches!(self.phase, Phase::Ready | Phase::Loading);
        if !shown || self.folder.as_deref() != Some(folder) {
            return None;
        }
        self.lines
            .iter()
            .find(|l| l.name == name && l.scope.as_deref() == scope)
            .cloned()
    }

    pub fn target(
        &self,
        folder: Option<&str>,
        name: &str,
        scope: Option<&str>,
    ) -> Option<(Line, String)> {
        let line = self.owned(folder, name, scope)?;
        let dir = std::path::Path::new(folder?);
        (dir.is_absolute() && dir.is_dir()).then(|| (line, dir.to_string_lossy().into_owned()))
    }

    pub fn remove_for(&self, folder: Option<&str>, line: &Line) -> Option<Request> {
        let (line, folder) = self.target(folder, &line.name, line.scope.as_deref())?;
        Some(remove_request(&line, &folder))
    }

    pub fn section(&self) -> Section {
        Section {
            title: t::chat::mcp_details_title().to_owned(),
            note: match self.phase {
                Phase::Idle | Phase::Loading if self.lines.is_empty() => {
                    Some(t::chat::mcp_details_loading().to_owned())
                }
                Phase::Failed => Some(t::chat::mcp_details_failed().to_owned()),
                Phase::Ready if self.lines.is_empty() => {
                    Some(t::chat::mcp_details_none().to_owned())
                }
                _ => None,
            },
            retry: self.phase == Phase::Failed,
            lines: self.lines.clone(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Section {
    pub title: String,
    pub note: Option<String>,
    pub retry: bool,
    pub lines: Vec<Line>,
}

#[cfg(test)]
#[path = "mcp_servers_tests.rs"]
mod tests;
