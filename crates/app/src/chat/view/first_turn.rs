use notchling_engine::outbox::{State, Tool as Provider};
use notchling_engine::sessions::{Agent, AgentGroup};
use notchling_locale as t;

use super::load::place;
use super::{now_ms, ChatView};
use crate::chat::activity::{self, Activity};
use crate::chat::data::Session;
use crate::chat::sidebar::is_unstarted_draft;
use crate::tools::live::{mark_working, ToolLive};
use crate::tools::requests::is_draft;

pub const START_WAIT_MS: i64 = 200_000;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FirstTurn {
    pub text: String,
    pub since_ms: i64,
    pub seen: bool,
}

impl FirstTurn {
    fn goes_on(&mut self, agent: &Agent, row: &str, live: &ToolLive, now_ms: i64) -> bool {
        if agent.group != AgentGroup::Completed || live.is_working(row) {
            self.seen = true;
            return true;
        }
        !self.seen
            && !live.has_ended(row)
            && agent.since_ms <= self.since_ms
            && now_ms - self.since_ms < START_WAIT_MS
    }
}

impl ChatView {
    pub(super) fn first_message_sent(&mut self, draft: &str, text: &str) {
        if !is_draft(draft) || self.tools.first.contains_key(draft) {
            return;
        }
        let now = now_ms();
        let line = text.lines().map(str::trim).find(|line| !line.is_empty());
        let name = line.filter(|_| is_unstarted_draft(draft));
        self.on_draft(draft, |agent| {
            if let Some(name) = name {
                agent.name = name.to_owned();
            }
            agent.since_ms = now;
        });
        let turn = FirstTurn {
            text: text.to_owned(),
            since_ms: now,
            seen: false,
        };
        self.tools.first.insert(draft.to_owned(), turn);
        self.loading = self.loading && self.selected.as_deref() != Some(draft);
        let mut rows = std::mem::take(&mut self.sessions);
        self.hold_first_turns(&mut rows);
        self.sessions = rows;
    }

    pub(super) fn first_message_failed(&mut self, id: &str, text: &str) {
        if self.tools.first.get(id).is_some_and(|t| t.text == text) {
            self.draft_over(id);
        }
    }

    pub(super) fn hold_first_turns(&mut self, rows: &mut Vec<Session>) {
        let now = now_ms();
        let ids: Vec<String> = self.tools.first.keys().cloned().collect();
        for id in ids {
            let Some(at) = rows.iter().position(|s| s.agent.id == id) else {
                continue;
            };
            let known = self.pending_row(&id).unwrap_or_else(|| id.clone());
            let Some(turn) = self.tools.first.get_mut(&id) else {
                continue;
            };
            let agent = &rows[at].agent;
            if !turn.goes_on(agent, &known, &self.tools.live, now) {
                self.tools.first.remove(&id);
            } else if agent.group == AgentGroup::Completed {
                let since = turn.since_ms;
                let mut row = rows.remove(at);
                mark_working(&mut row.agent);
                row.agent.since_ms = since;
                place(rows, row);
            }
        }
    }

    pub(super) fn first_message_waits(&self, id: &str) -> bool {
        self.tools.first.contains_key(id)
            && self.tools.outgoing.get(id).is_some_and(|o| !o.is_empty())
    }

    fn waits_to_start(&self) -> Option<(String, i64)> {
        let session = self.selected_session()?;
        if let Some(turn) = self.tools.first.get(&session.agent.id) {
            return Some((t::chat::thinking().to_owned(), turn.since_ms));
        }
        let rows = self.source.outbox_rows(&session.agent);
        let row = rows
            .iter()
            .find(|row| row.state == State::Sending && row.tool != Provider::Claude)?;
        let tool = super::outbox_rows::tool_name(row.tool);
        Some((t::chat::starting_tool(tool), row.updated_ms))
    }

    pub(super) fn turn_line(&self, working: bool) -> Option<Activity> {
        let now = now_ms();
        let line = activity::line(&self.conversation, working, now as f64 / 1000.0);
        let dated = line.as_ref().is_some_and(|line| line.stats.is_some());
        if !working || dated {
            return line;
        }
        let Some((text, since)) = self.waits_to_start() else {
            return line;
        };
        Some(Activity {
            text,
            stats: Some(activity::work_stats((now - since) / 1000, 0)),
            shells: line.and_then(|line| line.shells),
        })
    }
}
