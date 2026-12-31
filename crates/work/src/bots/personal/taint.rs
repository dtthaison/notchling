use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::connectors::{Connector, ToolClass};
use super::episodes::{MARK_PRIVATE, MARK_TAINTED};

pub const GUARD_UNSAVED: &str = "guard_unsaved";
pub const GUARD_UNSET: &str = "guard_unset";
pub const GUARD_NO_TOOL: &str = "guard_no_tool";

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct RunMarks {
    pub private: bool,
    pub tainted: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Gate {
    Allow,
    Card,
    Deny(&'static str),
}

impl RunMarks {
    pub const GUARDED: RunMarks = RunMarks {
        private: true,
        tainted: true,
    };
    pub const OUTSIDE: RunMarks = RunMarks {
        private: false,
        tainted: true,
    };

    pub fn and(self, other: RunMarks) -> RunMarks {
        RunMarks {
            private: self.private || other.private,
            tainted: self.tainted || other.tainted,
        }
    }

    pub fn is_clean(&self) -> bool {
        *self == RunMarks::default()
    }

    pub fn from_marks(marks: &[String]) -> RunMarks {
        RunMarks {
            private: marks.iter().any(|m| m == MARK_PRIVATE),
            tainted: marks.iter().any(|m| m == MARK_TAINTED),
        }
    }

    pub fn marks(&self) -> Vec<String> {
        let mut out = Vec::new();
        if self.private {
            out.push(MARK_PRIVATE.to_string());
        }
        if self.tainted {
            out.push(MARK_TAINTED.to_string());
        }
        out
    }

    pub fn unnoted() -> Vec<String> {
        RunMarks::GUARDED.marks()
    }

    pub fn after(&mut self, connector: &Connector, class: ToolClass) {
        match class {
            ToolClass::ReadPrivate => self.private = true,
            ToolClass::ReadUntrusted => {
                self.tainted = true;
                self.private |= connector.private;
            }
            ToolClass::Read => self.private |= connector.private,
            _ => {}
        }
    }

    pub fn trifecta(&self) -> bool {
        self.private && self.tainted
    }

    pub fn web_fetch(&self, host: &str, listed: &[String]) -> Gate {
        let host = host.trim_end_matches('.').to_ascii_lowercase();
        if host.is_empty() {
            return Gate::Deny("web_host_unreadable");
        }
        if self.trifecta() && !listed.iter().any(|h| h.eq_ignore_ascii_case(&host)) {
            return Gate::Deny("taint_host_not_listed");
        }
        Gate::Allow
    }

    pub fn connector_host(&self, connector: &Connector, host: &str) -> Gate {
        if self.trifecta() && !connector.listed_host(host) {
            return Gate::Deny("taint_host_not_listed");
        }
        Gate::Allow
    }

    pub fn tool_call(&self, connector: &Connector, tool: &str, granted: bool) -> Gate {
        let class = connector.class(tool);
        if connector.read_only && !class.is_read() {
            return Gate::Deny("connector_read_only");
        }
        match class {
            ToolClass::Destroy | ToolClass::Spend => Gate::Card,
            ToolClass::Send if self.trifecta() => Gate::Card,
            _ if !granted => Gate::Deny("tool_not_granted"),
            ToolClass::Send => Gate::Card,
            _ => Gate::Allow,
        }
    }

    pub fn memory_write_waits(&self) -> bool {
        self.tainted
    }
}

pub const WEB_TOOLS: &str = "WebFetch|WebSearch";
const SEARCH_TOOL: &str = "WebSearch";
pub const FETCH_FLAG: &str = "--bot-fetch";

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct FetchGate {
    pub private: bool,
    pub tainted: bool,
    pub listed: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub turn: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resume: Option<String>,
}

fn tool_of(event: &Value) -> Option<&str> {
    event.get("tool_name").and_then(Value::as_str)
}

pub fn is_fetch(event: &Value) -> bool {
    tool_of(event).is_some_and(|tool| WEB_TOOLS.split('|').any(|web| web == tool))
}

pub fn host_of(url: &str) -> String {
    let rest = url.split_once("://").map_or(url, |(_, r)| r);
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    let host = authority.rsplit_once('@').map_or(authority, |(_, h)| h);
    let host = match host.strip_prefix('[') {
        Some(v6) => v6.split(']').next().unwrap_or(""),
        None => host.split(':').next().unwrap_or(""),
    };
    host.to_string()
}

pub fn fetch_verdict(gate: Option<&FetchGate>, event: &Value) -> Gate {
    if !is_fetch(event) {
        return Gate::Allow;
    }
    let Some(gate) = gate else {
        return Gate::Allow;
    };
    let url = event
        .pointer("/tool_input/url")
        .and_then(Value::as_str)
        .unwrap_or("");
    let marks = RunMarks {
        private: gate.private,
        tainted: gate.tainted,
    };
    let host = match tool_of(event) {
        Some(SEARCH_TOOL) => SEARCH_TOOL.to_string(),
        _ => host_of(url),
    };
    marks.web_fetch(&host, &gate.listed)
}
