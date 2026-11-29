use notchling_locale as t;
use serde_json::{json, Value};

use super::items::{actions_for, shown_of, tasks_of, text, RowAction, Shown};
use super::model::{parked_line, reset_of, ParkedRow};
use super::reviews::{invisible, plain};
use crate::acting::Request;
use notchling_local_api::ops;

pub const STEER_MAX: usize = 2_000;
pub const TITLE_CHARS: usize = 160;
pub const NOTE_CHARS: usize = 2_000;
pub const PAGE: usize = 50;
pub const OUTPUTS_SHOWN: usize = 20;
const QUESTION_CHARS: usize = 600;
const WORK_OUTPUTS: &str = "work.outputs";

pub fn lines(value: &str, max: usize) -> String {
    let kept: String = value
        .chars()
        .filter(|c| (!c.is_control() || *c == '\n') && !invisible(*c))
        .collect();
    let mut out = String::new();
    let mut blank = 0;
    for line in kept.lines() {
        let line = line.trim_end();
        if line.is_empty() {
            blank += 1;
            if blank > 1 || out.is_empty() {
                continue;
            }
        } else {
            blank = 0;
        }
        if !out.is_empty() {
            out.push('\n');
        }
        out.push_str(line);
    }
    let out = out.trim_end().to_owned();
    if out.chars().count() <= max {
        return out;
    }
    let mut cut: String = out.chars().take(max.saturating_sub(1)).collect();
    cut.push('\u{2026}');
    cut
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EventRow {
    pub n: i64,
    pub at_ms: i64,
    pub line: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TaskRow {
    pub title: String,
    pub status: TaskStatus,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TaskStatus {
    Open,
    Doing,
    Done,
}

impl TaskStatus {
    pub fn word(self) -> &'static str {
        match self {
            TaskStatus::Open => t::bots::room_task_open(),
            TaskStatus::Doing => t::bots::room_task_doing(),
            TaskStatus::Done => t::bots::room_task_done(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NoteRow {
    pub n: i64,
    pub for_line: String,
    pub used_line: String,
    pub text: Option<String>,
    pub by_agent: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OutputRow {
    pub name: String,
    pub line: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChildRow {
    pub title: String,
    pub shown: Option<Shown>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Room {
    pub id: String,
    pub title: String,
    pub agent_title: bool,
    pub project: String,
    pub shown: Shown,
    pub parked_reason: Option<&'static str>,
    pub resets_ms: Option<i64>,
    pub since_ms: Option<i64>,
    pub held: bool,
    pub plan_waiting: bool,
    pub links: Vec<String>,
    pub session: Option<String>,
    pub question: Option<String>,
    pub tasks: Vec<TaskRow>,
    pub task_count: Option<(i64, i64)>,
    pub timeline: Vec<EventRow>,
    pub notes: Vec<NoteRow>,
    pub outputs: Vec<OutputRow>,
    pub children: Vec<ChildRow>,
    pub has_more: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RoomState {
    pub id: String,
    pub model: Option<Room>,
    pub error: Option<String>,
    pub limit: usize,
    pub answer: Option<bool>,
}

impl RoomState {
    pub fn open(id: &str) -> RoomState {
        RoomState {
            id: id.to_owned(),
            model: None,
            error: None,
            limit: PAGE,
            answer: None,
        }
    }
}

fn array<'a>(value: &'a Value, key: &str) -> impl Iterator<Item = &'a Value> {
    value
        .get(key)
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
}

fn who_word(by: &str) -> String {
    match by {
        "app" | "you" | "user" => t::bots::room_who_you().to_owned(),
        "code" | "daemon" => t::bots::room_who_code().to_owned(),
        other => plain(other, 24),
    }
}

fn state_word(text: &str) -> String {
    Shown::parse(text)
        .map(|s| s.word().to_owned())
        .unwrap_or_else(|| plain(text, 24))
}

pub fn event_line(event: &Value) -> String {
    let kind = text(event, "kind").unwrap_or_default();
    let line = match (kind.as_str(), text(event, "from"), text(event, "to")) {
        (_, Some(from), Some(to)) => t::bots::room_moved(&state_word(&from), &state_word(&to)),
        (_, None, Some(to)) => t::bots::room_moved_to(&state_word(&to)),
        ("note" | "steer", _, _) => t::bots::room_event_note().to_owned(),
        ("started", _, _) => t::bots::room_event_started().to_owned(),
        (_, _, _) if event.get("card").is_some_and(|c| !c.is_null()) => {
            let card = match event.get("card") {
                Some(Value::String(s)) => plain(s, 24),
                Some(other) => plain(&other.to_string(), 24),
                None => String::new(),
            };
            t::bots::room_event_card(&card)
        }
        _ => t::bots::room_event_other(&plain(&kind, 32)),
    };
    match text(event, "by") {
        Some(by) => t::bots::room_by(&line, &who_word(&by)),
        None => line,
    }
}

fn event_row(event: &Value) -> Option<EventRow> {
    Some(EventRow {
        n: event.get("n").and_then(Value::as_i64).unwrap_or(0),
        at_ms: event.get("atMs").and_then(Value::as_i64)?,
        line: event_line(event),
    })
}

fn task_status(status: &str) -> TaskStatus {
    match status {
        "done" => TaskStatus::Done,
        "doing" | "in_progress" | "active" => TaskStatus::Doing,
        _ => TaskStatus::Open,
    }
}

fn tasks_list(reply: &Value) -> Vec<TaskRow> {
    let list = if reply.get("taskList").is_some_and(Value::is_array) {
        "taskList"
    } else {
        "tasks"
    };
    array(reply, list)
        .filter_map(|task| {
            Some(TaskRow {
                title: plain(&text(task, "title")?, 120),
                status: task_status(&text(task, "status").unwrap_or_default()),
            })
        })
        .collect()
}

fn note_row(note: &Value) -> Option<NoteRow> {
    let by = text(note, "by").unwrap_or_default();
    let target = match note.get("for") {
        Some(Value::String(s)) if !s.is_empty() => plain(s, 24),
        _ => "next".to_owned(),
    };
    let for_line = t::bots::room_note_for(&target);
    let used_line = match note.get("usedBy") {
        Some(Value::String(run)) if !run.is_empty() => t::bots::room_note_used(&plain(run, 12)),
        _ => t::bots::room_note_unused().to_owned(),
    };
    Some(NoteRow {
        n: note.get("n").and_then(Value::as_i64).unwrap_or(0),
        for_line,
        used_line,
        text: text(note, "text").map(|body| lines(&body, NOTE_CHARS)),
        by_agent: !matches!(by.as_str(), "app" | "you" | "user" | "code" | ""),
    })
}

fn output_row(output: &Value) -> Option<OutputRow> {
    let name = text(output, "name")
        .or_else(|| {
            text(output, "path").map(|p| p.rsplit('/').next().unwrap_or_default().to_owned())
        })
        .or_else(|| text(output, "id"))?;
    let kind = plain(&text(output, "kind").unwrap_or_default(), 12);
    let kilobytes = output
        .get("bytes")
        .and_then(Value::as_u64)
        .map_or(0, |b| b.div_ceil(1024).max(1));
    let step = text(output, "step")
        .or_else(|| text(output, "bot"))
        .map(|s| plain(&s, 24))
        .unwrap_or_default();
    Some(OutputRow {
        name: plain(&name, 80),
        line: t::bots::room_output(
            &kind,
            &t::bots::room_output_size(&kilobytes.to_string()),
            &step,
        ),
    })
}

fn link_of(kind: &str, value: &Value) -> Option<String> {
    let shown = match value {
        Value::String(s) if !s.is_empty() => plain(s, 160),
        Value::Number(n) => format!("#{n}"),
        _ => return None,
    };
    Some(t::bots::room_link(kind, &shown))
}

fn links_of(reply: &Value) -> Vec<String> {
    let Some(links) = reply.get("links") else {
        return Vec::new();
    };
    let mut out = Vec::new();
    if let Some(line) = links
        .get("issue")
        .and_then(|v| link_of(t::bots::room_link_issue(), v))
    {
        out.push(line);
    }
    if let Some(line) = links
        .get("pr")
        .and_then(|v| link_of(t::bots::room_link_pr(), v))
    {
        out.push(line);
    }
    out
}

fn child_row(child: &Value) -> Option<ChildRow> {
    match child {
        Value::String(id) => Some(ChildRow {
            title: plain(id, 80),
            shown: None,
        }),
        Value::Object(_) => Some(ChildRow {
            title: plain(&text(child, "title").or_else(|| text(child, "id"))?, 80),
            shown: shown_of(child),
        }),
        _ => None,
    }
}

impl Room {
    pub fn from_reply(reply: &Value, outputs: Option<&Value>) -> Option<Room> {
        let item = reply.get("item").filter(|i| i.is_object()).unwrap_or(reply);
        let id = text(item, "id")?;
        let shown = shown_of(item)?;
        let state = text(item, "state").unwrap_or_default();
        let detail = text(item, "detail").unwrap_or_default();
        let origin = text(item, "origin").unwrap_or_default();
        let mut timeline: Vec<EventRow> = array(reply, "events").filter_map(event_row).collect();
        timeline.sort_by_key(|e| (e.at_ms, e.n));
        let mut notes: Vec<NoteRow> = array(reply, "notes").filter_map(note_row).collect();
        notes.sort_by_key(|n| n.n);
        let parked_reason = (shown == Shown::Parked).then(|| match detail.as_str() {
            "limit" => t::bots::room_parked_limit(),
            "by_you" => t::bots::room_parked_you(),
            _ => t::bots::room_parked_other(),
        });
        Some(Room {
            title: plain(&text(item, "title").unwrap_or_default(), TITLE_CHARS),
            agent_title: shown == Shown::Proposed
                || matches!(origin.as_str(), "agent" | "proposal"),
            project: plain(&text(item, "project").unwrap_or_default(), 48),
            parked_reason,
            resets_ms: if shown == Shown::Parked {
                reset_of(reply)
            } else {
                None
            },
            since_ms: item
                .get("since")
                .and_then(Value::as_i64)
                .or_else(|| item.get("updatedMs").and_then(Value::as_i64)),
            held: item.get("held").and_then(Value::as_bool) == Some(true),
            plan_waiting: state == "waiting_for_you:plan"
                || (shown == Shown::WaitingForYou && detail == "plan"),
            links: links_of(item),
            session: text(reply, "session").or_else(|| text(item, "session")),
            question: (shown == Shown::Blocked)
                .then(|| text(reply, "question").or_else(|| text(item, "question")))
                .flatten()
                .map(|q| lines(&q, QUESTION_CHARS)),
            tasks: tasks_list(reply),
            task_count: tasks_of(item),
            timeline,
            notes,
            outputs: outputs
                .map(|o| {
                    array(o, "outputs")
                        .filter_map(output_row)
                        .take(OUTPUTS_SHOWN)
                        .collect()
                })
                .unwrap_or_default(),
            children: array(reply, "children")
                .chain(array(item, "children"))
                .filter_map(child_row)
                .collect(),
            has_more: reply.get("hasMore").and_then(Value::as_bool) == Some(true),
            shown,
            id,
        })
    }

    pub fn actions(&self) -> Vec<RowAction> {
        actions_for(self.shown, self.held, false)
    }

    pub fn parked_text(&self, now_ms: i64) -> Option<String> {
        let reason = self.parked_reason?;
        let mut out = t::bots::room_parked(reason);
        if let Some(ms) = self.resets_ms {
            let row = ParkedRow {
                id: self.id.clone(),
                title: String::new(),
                resets_ms: Some(ms),
            };
            out = [out, parked_line(&row, now_ms)].join(". ");
        }
        Some(out)
    }

    pub fn answers_question(&self) -> bool {
        self.shown == Shown::Blocked
    }
}

pub fn can_send(text: &str) -> bool {
    let chars = text.trim().chars().count();
    chars > 0 && chars <= STEER_MAX
}

pub fn steer_key(item: &str, now_ms: i64, seq: u32) -> String {
    format!("steer-{item}-{now_ms}-{seq}")
}

pub fn steer_request(item: &str, text: &str, answer: bool, key: &str) -> Request {
    let mut args = json!({"id": item, "text": text.trim(), "for": "next", "key": key});
    if answer {
        args["answer"] = json!(true);
    }
    Request {
        op: ops::WORK_STEER,
        args,
    }
}

pub fn room_request(id: &str, limit: usize) -> Request {
    Request {
        op: ops::WORK_GET,
        args: json!({"id": id, "events": true, "limit": limit}),
    }
}

pub fn outputs_request(id: &str) -> Request {
    Request {
        op: WORK_OUTPUTS,
        args: json!({"id": id, "limit": OUTPUTS_SHOWN}),
    }
}

pub fn form_url(reply: &Value) -> Option<String> {
    text(reply, "form").filter(|url| url.starts_with("https://github.com/"))
}

#[cfg(test)]
#[path = "room_tests.rs"]
mod tests;
