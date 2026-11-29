use notchling_kit::Ink;
use notchling_locale as t;
use serde_json::{json, Value};

use super::reviews::plain;
use crate::acting::Request;
use notchling_local_api::ops;

pub const TITLE_CHARS: usize = 120;
pub const LIST_LIMIT: usize = 200;
pub const FINISHED_MS: i64 = 7 * 24 * 60 * 60 * 1000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shown {
    WaitingForYou,
    Blocked,
    Review,
    Building,
    Planning,
    Queued,
    Parked,
    Proposed,
    Done,
    Closed,
}

impl Shown {
    pub const ORDER: [Shown; 10] = [
        Shown::WaitingForYou,
        Shown::Blocked,
        Shown::Review,
        Shown::Building,
        Shown::Planning,
        Shown::Queued,
        Shown::Parked,
        Shown::Proposed,
        Shown::Done,
        Shown::Closed,
    ];

    pub fn parse(text: &str) -> Option<Shown> {
        let head = text.split(':').next().unwrap_or(text);
        Some(match head {
            "waiting_for_you" => Shown::WaitingForYou,
            "blocked" | "stuck" => Shown::Blocked,
            "review" => Shown::Review,
            "building" | "split" => Shown::Building,
            "planning" => Shown::Planning,
            "queued" => Shown::Queued,
            "parked" => Shown::Parked,
            "proposed" => Shown::Proposed,
            "done" => Shown::Done,
            "closed" => Shown::Closed,
            _ => return None,
        })
    }

    pub fn word(self) -> &'static str {
        match self {
            Shown::WaitingForYou => t::bots::work_state_waiting(),
            Shown::Blocked => t::bots::work_state_blocked(),
            Shown::Review => t::bots::work_state_review(),
            Shown::Building => t::bots::work_state_building(),
            Shown::Planning => t::bots::work_state_planning(),
            Shown::Queued => t::bots::work_state_queued(),
            Shown::Parked => t::bots::work_state_parked(),
            Shown::Proposed => t::bots::work_state_proposed(),
            Shown::Done => t::bots::work_state_done(),
            Shown::Closed => t::bots::work_state_closed(),
        }
    }

    pub fn ink(self) -> Ink {
        match self {
            Shown::WaitingForYou | Shown::Proposed => Ink::Needs,
            Shown::Blocked => Ink::Expired,
            Shown::Review | Shown::Building | Shown::Planning | Shown::Parked => Ink::Working,
            Shown::Queued | Shown::Closed => Ink::TextFaint,
            Shown::Done => Ink::Done,
        }
    }

    pub fn finished(self) -> bool {
        matches!(self, Shown::Done | Shown::Closed)
    }

    pub fn running(self) -> bool {
        matches!(self, Shown::Review | Shown::Building | Shown::Planning)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Group {
    State(Shown),
    Finished,
}

impl Group {
    pub fn word(self) -> &'static str {
        match self {
            Group::State(shown) => shown.word(),
            Group::Finished => t::bots::work_state_finished(),
        }
    }

    pub fn ink(self) -> Ink {
        match self {
            Group::State(shown) => shown.ink(),
            Group::Finished => Ink::TextFaint,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WorkRow {
    pub id: String,
    pub project: String,
    pub title: String,
    pub number: Option<u64>,
    pub shown: Shown,
    pub plan_waiting: bool,
    pub since_ms: Option<i64>,
    pub bot: Option<String>,
    pub tasks: Option<(i64, i64)>,
    pub held: bool,
    pub agent_title: bool,
    pub priority: i64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RowAction {
    Approve,
    Reject,
    Park,
    Retry,
    Stop,
    OpenPlan,
}

impl RowAction {
    pub fn word(self) -> &'static str {
        match self {
            RowAction::Approve => t::bots::work_approve(),
            RowAction::Reject => t::bots::work_reject(),
            RowAction::Park => t::bots::work_park(),
            RowAction::Retry => t::bots::work_retry(),
            RowAction::Stop => t::bots::work_stop(),
            RowAction::OpenPlan => t::bots::work_open_plan(),
        }
    }

    pub fn key(self) -> &'static str {
        match self {
            RowAction::Approve => "approve",
            RowAction::Reject => "reject",
            RowAction::Park => "park",
            RowAction::Retry => "retry",
            RowAction::Stop => "stop",
            RowAction::OpenPlan => "plan",
        }
    }

    pub fn request(self, id: &str) -> Option<Request> {
        let op = match self {
            RowAction::Approve => ops::WORK_APPROVE,
            RowAction::Reject => ops::WORK_REJECT,
            RowAction::Park => ops::WORK_PARK,
            RowAction::Retry => ops::WORK_RETRY,
            RowAction::Stop => ops::WORK_STOP,
            RowAction::OpenPlan => return None,
        };
        Some(Request {
            op,
            args: json!({"id": id}),
        })
    }
}

pub fn actions_for(shown: Shown, held: bool, plan_waiting: bool) -> Vec<RowAction> {
    match shown {
        Shown::Proposed => vec![RowAction::Approve, RowAction::Reject],
        Shown::WaitingForYou if plan_waiting => {
            vec![RowAction::OpenPlan, RowAction::Park, RowAction::Reject]
        }
        Shown::WaitingForYou => vec![RowAction::Park, RowAction::Reject],
        Shown::Blocked => vec![RowAction::Retry, RowAction::Park, RowAction::Reject],
        Shown::Parked => vec![RowAction::Retry, RowAction::Reject],
        Shown::Queued => vec![RowAction::Park, RowAction::Reject],
        Shown::Review | Shown::Building | Shown::Planning if held => {
            vec![RowAction::Retry, RowAction::Park]
        }
        Shown::Review | Shown::Building | Shown::Planning => {
            vec![RowAction::Stop, RowAction::Park]
        }
        Shown::Done | Shown::Closed => Vec::new(),
    }
}

impl WorkRow {
    pub fn actions(&self) -> Vec<RowAction> {
        actions_for(self.shown, self.held, self.plan_waiting)
    }

    pub fn in_state(&self, now_ms: i64) -> String {
        let word = self.shown.word();
        match self.since_ms {
            Some(since) if since > 0 && now_ms >= since => {
                t::bots::work_in_state(word, &crate::chat::format::age(now_ms, since))
            }
            _ => word.to_owned(),
        }
    }

    pub fn tasks_line(&self) -> Option<String> {
        self.tasks
            .map(|(done, total)| t::bots::work_tasks(&done.to_string(), &total.to_string()))
    }

    pub fn issue_line(&self) -> Option<String> {
        self.number
            .map(|number| t::bots::work_issue(&number.to_string()))
    }
}

pub fn text(value: &Value, key: &str) -> Option<String> {
    value
        .get(key)
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
}

pub fn issue_number(links: &Value) -> Option<u64> {
    let issue = links.get("issue")?;
    match issue {
        Value::Number(n) => n.as_u64(),
        Value::String(s) => trailing_number(s),
        Value::Object(_) => issue
            .get("number")
            .and_then(Value::as_u64)
            .or_else(|| text(issue, "url").and_then(|u| trailing_number(&u))),
        _ => None,
    }
}

fn trailing_number(text: &str) -> Option<u64> {
    let digits: String = text
        .trim_end_matches('/')
        .chars()
        .rev()
        .take_while(char::is_ascii_digit)
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .collect();
    digits.parse().ok()
}

pub fn shown_of(item: &Value) -> Option<Shown> {
    text(item, "shown")
        .and_then(|s| Shown::parse(&s))
        .or_else(|| text(item, "state").and_then(|s| Shown::parse(&s)))
}

fn bot_of(item: &Value) -> Option<String> {
    let step = item.get("step");
    step.and_then(|s| text(s, "bot").or_else(|| s.as_str().map(str::to_owned)))
        .or_else(|| text(item, "bot"))
        .or_else(|| text(item, "owner"))
        .map(|bot| plain(&bot, 24))
        .filter(|bot| !bot.is_empty())
}

pub fn tasks_of(item: &Value) -> Option<(i64, i64)> {
    let tasks = item.get("tasks")?;
    let total = tasks.get("total").and_then(Value::as_i64)?;
    let done = tasks.get("done").and_then(Value::as_i64).unwrap_or(0);
    (total > 0).then_some((done.min(total), total))
}

fn row_of(item: &Value) -> Option<WorkRow> {
    let id = text(item, "id")?;
    let shown = shown_of(item)?;
    let state = text(item, "state").unwrap_or_default();
    let detail = text(item, "detail").unwrap_or_default();
    let origin = text(item, "origin").unwrap_or_default();
    Some(WorkRow {
        project: plain(&text(item, "project").unwrap_or_default(), 48),
        title: plain(&text(item, "title").unwrap_or_default(), TITLE_CHARS),
        number: item.get("links").and_then(issue_number),
        plan_waiting: state == "waiting_for_you:plan"
            || (shown == Shown::WaitingForYou && detail == "plan"),
        since_ms: item
            .get("since")
            .and_then(Value::as_i64)
            .or_else(|| item.get("updatedMs").and_then(Value::as_i64)),
        bot: bot_of(item),
        tasks: tasks_of(item),
        held: item.get("held").and_then(Value::as_bool) == Some(true),
        agent_title: shown == Shown::Proposed || matches!(origin.as_str(), "agent" | "proposal"),
        priority: item.get("priority").and_then(Value::as_i64).unwrap_or(0),
        id,
        shown,
    })
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Filter {
    pub project: Option<String>,
    pub state: Option<Shown>,
    pub bot: Option<String>,
}

impl Filter {
    pub fn keeps(&self, row: &WorkRow) -> bool {
        self.project.as_ref().is_none_or(|p| *p == row.project)
            && self.state.is_none_or(|s| s == row.shown)
            && self
                .bot
                .as_ref()
                .is_none_or(|b| row.bot.as_ref() == Some(b))
    }
}

pub fn cycle(options: &[String], current: Option<&String>) -> Option<String> {
    match current {
        None => options.first().cloned(),
        Some(now) => {
            let at = options.iter().position(|o| o == now)?;
            options.get(at + 1).cloned()
        }
    }
}

pub fn cycle_state(current: Option<Shown>) -> Option<Shown> {
    match current {
        None => Some(Shown::ORDER[0]),
        Some(now) => {
            let at = Shown::ORDER.iter().position(|s| *s == now)?;
            Shown::ORDER.get(at + 1).copied()
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct WorkBoard {
    pub rows: Vec<WorkRow>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WorkGroup<'a> {
    pub group: Group,
    pub rows: Vec<&'a WorkRow>,
}

impl WorkBoard {
    pub fn from_reply(reply: &Value) -> WorkBoard {
        let rows = reply
            .get("items")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(row_of)
            .take(LIST_LIMIT)
            .collect();
        WorkBoard { rows }
    }

    pub fn is_empty(&self) -> bool {
        self.rows.is_empty()
    }

    pub fn projects(&self) -> Vec<String> {
        sorted_unique(self.rows.iter().map(|r| r.project.clone()))
    }

    pub fn bots(&self) -> Vec<String> {
        sorted_unique(self.rows.iter().filter_map(|r| r.bot.clone()))
    }

    pub fn groups(&self, filter: &Filter, now_ms: i64) -> Vec<WorkGroup<'_>> {
        let kept: Vec<&WorkRow> = self
            .rows
            .iter()
            .filter(|r| filter.keeps(r))
            .filter(|r| !r.shown.finished() || r.since_ms.is_none_or(|s| now_ms - s <= FINISHED_MS))
            .collect();
        let mut out = Vec::new();
        for shown in Shown::ORDER.iter().copied().filter(|s| !s.finished()) {
            let mut rows: Vec<&WorkRow> =
                kept.iter().copied().filter(|r| r.shown == shown).collect();
            rows.sort_by_key(|r| (std::cmp::Reverse(r.priority), r.since_ms.unwrap_or(0)));
            if !rows.is_empty() {
                out.push(WorkGroup {
                    group: Group::State(shown),
                    rows,
                });
            }
        }
        let mut done: Vec<&WorkRow> = kept
            .iter()
            .copied()
            .filter(|r| r.shown.finished())
            .collect();
        done.sort_by_key(|r| std::cmp::Reverse(r.since_ms.unwrap_or(0)));
        if !done.is_empty() {
            out.push(WorkGroup {
                group: Group::Finished,
                rows: done,
            });
        }
        out
    }

    pub fn top_line(&self) -> String {
        let count = |keep: fn(Shown) -> bool| self.rows.iter().filter(|r| keep(r.shown)).count();
        let waiting = count(|s| s == Shown::WaitingForYou);
        let blocked = count(|s| s == Shown::Blocked);
        let running = count(Shown::running);
        let proposed = count(|s| s == Shown::Proposed);
        let mut parts = Vec::new();
        if waiting > 0 {
            parts.push(t::bots::work_top_waiting(&waiting.to_string()));
        }
        if blocked > 0 {
            parts.push(t::bots::work_top_blocked(&blocked.to_string()));
        }
        if running > 0 {
            parts.push(t::bots::work_top_running(&running.to_string()));
        }
        if proposed > 0 {
            parts.push(t::bots::work_top_proposed(&proposed.to_string()));
        }
        parts.join(" \u{00B7} ")
    }
}

fn sorted_unique(items: impl Iterator<Item = String>) -> Vec<String> {
    let mut out: Vec<String> = items.filter(|s| !s.is_empty()).collect();
    out.sort();
    out.dedup();
    out
}

pub fn list_request() -> Request {
    Request {
        op: ops::WORK_LIST,
        args: json!({"limit": LIST_LIMIT}),
    }
}

#[cfg(test)]
#[path = "items_tests.rs"]
mod tests;
