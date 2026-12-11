use serde::Serialize;

use super::connectors::{Connector, ToolClass};
use super::episodes::{MARK_PRIVATE, MARK_TAINTED};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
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
