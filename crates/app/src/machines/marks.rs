use std::collections::BTreeMap;
use std::path::PathBuf;

use notchling_local_api::{ops, Client, ClientError, ClientKind, ConnectOptions, CALL_TIMEOUT};
use notchling_locale as t;
use serde_json::{json, Value};

use crate::bots::reviews::plain as plain_text;

const NAME_CHARS: usize = 60;
const TOOLS_SHOWN: usize = 6;
const AT_ONCE_MAX: u64 = 99;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum MarkKind {
    Checks,
    Model,
    Publish,
}

impl MarkKind {
    fn of(name: &str) -> Option<MarkKind> {
        match name {
            "checks" => Some(MarkKind::Checks),
            "model" => Some(MarkKind::Model),
            "publish" => Some(MarkKind::Publish),
            _ => None,
        }
    }

    fn word(self) -> &'static str {
        match self {
            MarkKind::Checks => t::bots::board_mark_checks(),
            MarkKind::Model => t::bots::board_mark_model(),
            MarkKind::Publish => t::bots::board_mark_publish(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NodeMark {
    pub kind: MarkKind,
    pub at_once: Option<u64>,
    pub tools: Vec<String>,
}

impl NodeMark {
    pub fn line(&self) -> String {
        let mut line = self.kind.word().to_owned();
        if let Some(count) = self.at_once.filter(|n| *n > 0) {
            line.push_str(", ");
            line.push_str(&t::bots::board_mark_at_once(&count.to_string()));
        }
        if !self.tools.is_empty() {
            line.push_str(", ");
            line.push_str(&t::bots::board_mark_tools(&self.tools.join(", ")));
        }
        line
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Marks {
    nodes: BTreeMap<String, Vec<NodeMark>>,
}

impl Marks {
    pub fn from_reply(reply: &Value) -> Marks {
        let mut nodes: BTreeMap<String, Vec<NodeMark>> = BTreeMap::new();
        let rows = reply
            .get("marks")
            .and_then(Value::as_array)
            .into_iter()
            .flatten();
        for row in rows {
            let Some(node) = row
                .get("node")
                .and_then(Value::as_str)
                .map(|n| plain_text(n, NAME_CHARS))
                .filter(|n| !n.is_empty())
            else {
                continue;
            };
            let Some(kind) = row
                .get("kind")
                .and_then(Value::as_str)
                .and_then(MarkKind::of)
            else {
                continue;
            };
            let tools = row
                .get("tools")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
                .map(|n| plain_text(n, NAME_CHARS))
                .filter(|n| !n.is_empty())
                .take(TOOLS_SHOWN)
                .collect();
            let at_once = row
                .get("atOnce")
                .and_then(Value::as_u64)
                .map(|n| n.min(AT_ONCE_MAX));
            let marks = nodes.entry(node).or_default();
            if !marks.iter().any(|m| m.kind == kind) {
                marks.push(NodeMark {
                    kind,
                    at_once,
                    tools,
                });
            }
        }
        for marks in nodes.values_mut() {
            marks.sort_by_key(|m| m.kind);
        }
        Marks { nodes }
    }

    pub fn is_empty(&self) -> bool {
        self.nodes.is_empty()
    }

    pub fn of(&self, node: &str) -> &[NodeMark] {
        self.nodes.get(node).map_or(&[], Vec::as_slice)
    }

    pub fn lines(&self, node: &str) -> Vec<String> {
        self.of(node).iter().map(NodeMark::line).collect()
    }

    pub fn heading() -> &'static str {
        t::bots::board_marks()
    }

    pub fn none_word() -> &'static str {
        t::bots::board_mark_none()
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MarksError {
    NotRunning,
    Bad(String),
}

pub trait MarksFeed: Send + Sync {
    fn get(&self) -> Result<Marks, MarksError>;
}

pub struct DaemonMarks {
    pub socket: PathBuf,
}

impl MarksFeed for DaemonMarks {
    fn get(&self) -> Result<Marks, MarksError> {
        let options = ConnectOptions {
            timeout: CALL_TIMEOUT,
            ..ConnectOptions::default()
        };
        let mut client = Client::connect_with(
            &self.socket,
            ClientKind::App,
            env!("CARGO_PKG_VERSION"),
            &options,
        )
        .map_err(|_| MarksError::NotRunning)?;
        match client.call(ops::BOTS_MARKS, json!({})) {
            Ok(reply) => Ok(Marks::from_reply(&reply)),
            Err(ClientError::Api(e)) => Err(MarksError::Bad(e.message)),
            Err(ClientError::Protocol(e)) => Err(MarksError::Bad(e)),
            Err(_) => Err(MarksError::NotRunning),
        }
    }
}

pub struct FixedMarks(pub Result<Marks, MarksError>);

impl MarksFeed for FixedMarks {
    fn get(&self) -> Result<Marks, MarksError> {
        self.0.clone()
    }
}

pub fn fixed_marks() -> Marks {
    Marks::from_reply(&json!({"marks": [
        {"node": "m1", "kind": "checks", "atOnce": 2, "tools": ["cargo", "git"]},
        {"node": "m1", "kind": "model", "atOnce": 1, "tools": []},
        {"node": "mac", "kind": "publish", "atOnce": null, "tools": []}
    ]}))
}

#[cfg(test)]
#[path = "marks_tests.rs"]
mod tests;
