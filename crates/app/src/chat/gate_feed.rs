use std::collections::BTreeMap;

use notchling_engine::sessions::Agent;
use notchling_locale as t;
use serde_json::Value;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Verdict {
    Pass,
    Block,
    GaveUp,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GateRow {
    pub verdict: Verdict,
    pub why: Option<String>,
    pub reason: Option<String>,
    pub attempt: u32,
    pub project: String,
    pub at: String,
}

impl GateRow {
    pub fn parse(data: &Value) -> Option<GateRow> {
        let text = |key: &str| data.get(key).and_then(Value::as_str).map(str::to_owned);
        let verdict = match text("verdict")?.as_str() {
            "pass" => Verdict::Pass,
            "block" => Verdict::Block,
            "gave_up" => Verdict::GaveUp,
            _ => return None,
        };
        Some(GateRow {
            verdict,
            why: text("why"),
            reason: text("reason"),
            attempt: data
                .get("attempt")
                .and_then(Value::as_u64)
                .and_then(|n| u32::try_from(n).ok())
                .unwrap_or(0),
            project: text("project").unwrap_or_default(),
            at: text("at").unwrap_or_default(),
        })
    }

    pub fn failed(&self) -> bool {
        self.verdict != Verdict::Pass
    }

    pub fn line(&self) -> String {
        match self.verdict {
            Verdict::Block => t::chat::gate_failed(self.attempt),
            Verdict::GaveUp => t::chat::gate_gave_up(self.attempt),
            Verdict::Pass => match self.why.as_deref() {
                Some("green") => t::chat::gate_passed(),
                Some("unchanged") => t::chat::gate_unchanged(),
                Some("timeout") => t::chat::gate_running(),
                _ => t::chat::gate_skipped(),
            }
            .to_owned(),
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct GateFeed {
    rows: BTreeMap<String, GateRow>,
}

impl GateFeed {
    pub fn apply(&mut self, data: &Value) -> bool {
        let Some(session) = data.get("session").and_then(Value::as_str) else {
            return false;
        };
        let Some(row) = GateRow::parse(data) else {
            return false;
        };
        if self.rows.get(session) == Some(&row) {
            return false;
        }
        self.rows.insert(session.to_owned(), row);
        true
    }

    pub fn get(&self, session: &str) -> Option<&GateRow> {
        self.rows.get(session)
    }

    pub fn of(&self, agent: &Agent) -> Option<&GateRow> {
        self.rows
            .get(&agent.id)
            .or_else(|| agent.session_id().and_then(|id| self.rows.get(&id)))
    }

    pub fn any_failed(&self) -> bool {
        self.rows.values().any(GateRow::failed)
    }
}

#[cfg(test)]
#[path = "gate_feed_tests.rs"]
mod tests;
