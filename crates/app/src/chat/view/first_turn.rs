use std::collections::HashSet;
use std::time::{Duration, Instant};

use notchling_engine::outbox::Via;
use notchling_engine::sessions::{Agent, AgentGroup};
use notchling_locale as t;

use gpui::Context;
use serde_json::Value;

use super::load::place;
use super::{now_ms, ChatView};
use crate::acting::{Acting, Request};
use crate::chat::activity::{self, Activity};
use crate::chat::data::Session;
use crate::chat::outbox::{Bubble, OutboxRow};
use crate::chat::sidebar::is_unstarted_draft;
use crate::tools::live::{mark_working, Follow, ToolLive};
use crate::tools::requests::is_draft;

pub const START_WAIT_MS: i64 = 200_000;
pub const START_WAIT: Duration = Duration::from_millis(START_WAIT_MS as u64);

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Starting {
    pub text: String,
    pub since: Instant,
    pub start: Option<String>,
    pub pid: Option<u32>,
}

impl Starting {
    pub fn new(text: &str, reply: &Value) -> Starting {
        Starting {
            text: text.to_owned(),
            since: Instant::now(),
            start: reply["start"].as_str().map(str::to_owned),
            pid: reply["pid"].as_u64().and_then(|pid| pid.try_into().ok()),
        }
    }

    pub fn is_lost(&self, daemon: Option<(u32, Instant)>, now: Instant) -> bool {
        let replaced = daemon.is_some_and(|(pid, connected)| {
            connected > self.since && self.pid.is_some_and(|ours| ours != pid)
        });
        replaced || now.saturating_duration_since(self.since) >= START_WAIT
    }
}

#[derive(Default)]
pub struct PutBack {
    boxed: HashSet<(String, i64)>,
    leaving: HashSet<(String, i64)>,
}

impl PutBack {
    pub fn hide(&self, bubbles: &mut Vec<Bubble>) {
        bubbles.retain(|bubble| !self.leaving.iter().any(|(id, _)| *id == bubble.id));
    }
}

fn holds_whole(draft: &str, text: &str) -> bool {
    format!("\n\n{draft}\n\n").contains(&format!("\n\n{text}\n\n"))
}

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
        self.source.starts_over(draft);
        self.tools.live.starts_over(draft);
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

    pub(super) fn wait_for_the_name(
        &mut self,
        draft: &str,
        text: &str,
        reply: &Value,
        cx: &mut Context<Self>,
    ) {
        let starting = Starting::new(text, reply);
        self.tools.starting.insert(draft.to_owned(), starting);
        let wait = START_WAIT + Duration::from_millis(200);
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(wait).await;
            this.update(cx, |view, cx| view.follow_starting_drafts(cx))
                .ok();
        })
        .detach();
    }

    pub(super) fn start_lost(&self, draft: &str) -> bool {
        let starting = self.tools.starting.get(draft);
        starting.is_some_and(|s| s.is_lost(self.source.daemon(), Instant::now()))
    }

    pub(super) fn follow_start(&self, draft: &str) -> Follow {
        let starting = self.tools.starting.get(draft);
        let start = starting.and_then(|s| s.start.as_deref());
        self.tools.live.follow(start.unwrap_or(draft))
    }

    pub(super) fn start_failed(&mut self, draft: &str, why: String, cx: &mut Context<Self>) {
        let Some(sent) = self.tools.starting.remove(draft).map(|s| s.text) else {
            return;
        };
        self.tools.take_outgoing(draft, &sent);
        self.draft_over(draft);
        self.tools.gate.unmark(draft);
        self.put_text_back(draft, sent, cx);
        if self.selected.as_deref() == Some(draft) {
            self.tools.error = Some(why);
        }
    }

    pub(super) fn put_text_back(&mut self, row: &str, sent: String, cx: &mut Context<Self>) {
        let typed = self.tools.drafts.remove(row).unwrap_or_default();
        let back = if typed.is_empty() {
            sent
        } else {
            format!("{sent}\n\n{typed}")
        };
        self.put_draft(row, back, cx);
    }

    pub(super) fn put_back_taken(&mut self, cx: &mut Context<Self>) {
        let Some(agent) = self.selected_session().map(|s| s.agent.clone()) else {
            return;
        };
        let editing = self.tools.editing.as_ref();
        if agent.node.is_some()
            || editing.is_some_and(|editing| editing.chat_row == agent.id)
            || self.acting(cx) != Acting::On
        {
            return;
        }
        for back in self.source.outbox_rows(&agent).into_iter().rev() {
            let key = (back.id.clone(), back.updated_ms);
            let ours = back.is_taken_back() && back.via != Via::Agent;
            if !ours || self.tools.put_back.leaving.contains(&key) {
                continue;
            }
            let fresh = self.tools.put_back.boxed.insert(key);
            if fresh && !holds_whole(self.tools.draft(&agent.id), &back.text) {
                self.put_text_back(&agent.id, back.text.clone(), cx);
            }
            let draft = self.tools.draft(&agent.id).to_owned();
            if self.save_draft(&agent.id, &draft, cx) {
                self.drop_put_back(back, cx);
            }
        }
    }

    fn drop_put_back(&mut self, back: OutboxRow, cx: &mut Context<Self>) {
        let request = Request::outbox_remove(&back.id, &back.session, &back.text);
        let key = (back.id, back.updated_ms);
        self.tools.put_back.leaving.insert(key.clone());
        let actions = self.acts(cx).actions;
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { actions.send_full(&request) })
                .await;
            if result.is_err() {
                this.update(cx, |view, cx| {
                    view.tools.put_back.leaving.remove(&key);
                    cx.notify();
                })
                .ok();
            }
        })
        .detach();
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
            let starting = self.tools.starting.contains_key(&id);
            if !turn.goes_on(agent, &known, &self.tools.live, now) && !starting {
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
        let row = rows.iter().find(|row| row.is_starting())?;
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
