pub mod landed;
mod latest;
pub(crate) mod past;
mod status;

#[cfg(test)]
mod bounds_tests;
#[cfg(test)]
mod landed_tests;
#[cfg(test)]
mod parser_tests;
#[cfg(test)]
mod status_tests;

pub use latest::latest;
pub use status::{state, tail, State, Tail};

use super::codex::stamped::{Stamp, Stamped};
use super::conversation::{clip, held, make_call, result_text, written_lines};
use super::limits;
use super::model::*;
use super::tail::{Cursors, LineParser, LONG_LINE_SCAN, MAX_LINE_BYTES};
use super::text::{one_line, prefix_chars};
use super::util::{count_of, parse_object, str_of};
use serde_json::{Map, Value};
use std::collections::{HashMap, HashSet};
use std::fs::File;
use std::io::Read;
use std::path::Path;
use std::sync::{Arc, OnceLock};

const HEAD_BYTES: u64 = 1_500_000;
const TITLE_CHARS: usize = 80;
const DIFF_ROWS: usize = 60;
const MAX_ITEMS: usize = 20_000;
const KEEP_ITEMS: usize = 15_000;
const MAX_FILES: usize = 500;
const MAX_QUEUED: usize = 200;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Meta {
    pub id: String,
    pub cwd: String,
    pub endpoint: String,
    pub host: String,
    pub model: String,
    pub mode: String,
    pub parent: Option<String>,
    pub started: i64,
    pub first_prompt: Option<String>,
}

pub fn title_of(text: &str) -> String {
    let line = text
        .split(['\n', '\r'])
        .map(str::trim)
        .find(|l| !l.is_empty())
        .unwrap_or("");
    if line.chars().count() > TITLE_CHARS {
        format!("{}…", prefix_chars(line, TITLE_CHARS - 1))
    } else {
        line.to_string()
    }
}

pub fn meta(path: &str) -> Option<Meta> {
    static OPEN: Stamped<Option<Meta>> = Stamped::new();
    match Stamp::of(Path::new(path)) {
        Some(stamp) => OPEN.get(path, stamp, || read_meta(path)),
        None => read_meta(path),
    }
}

fn read_meta(path: &str) -> Option<Meta> {
    let mut head = Vec::new();
    File::open(path)
        .ok()?
        .take(HEAD_BYTES)
        .read_to_end(&mut head)
        .ok()?;
    let mut found: Option<Meta> = None;
    for line in head.split(|&b| b == b'\n') {
        let Some(map) = parse_object(line) else {
            continue;
        };
        let value = Value::Object(map);
        match str_of(&value, "t") {
            Some("meta") if found.is_none() => {
                let text = |key: &str| str_of(&value, key).unwrap_or("").to_string();
                found = Some(Meta {
                    id: text("id"),
                    cwd: text("cwd"),
                    endpoint: text("endpoint"),
                    host: text("host"),
                    model: text("model"),
                    mode: text("mode"),
                    parent: str_of(&value, "parent")
                        .filter(|p| !p.is_empty())
                        .map(String::from),
                    started: value.get("ts").and_then(Value::as_i64).unwrap_or(0),
                    first_prompt: None,
                });
            }
            Some("user") => {
                if let Some(meta) = found.as_mut() {
                    let text = str_of(&value, "text").unwrap_or("").trim();
                    if !text.is_empty() {
                        meta.first_prompt = Some(title_of(text));
                        break;
                    }
                }
            }
            _ => {}
        }
    }
    found.filter(|m| !m.id.is_empty())
}

#[derive(Default)]
pub struct Parser {
    items: Vec<ChatItem>,
    facts: SessionFacts,
    tasks: Vec<TaskEntry>,
    files: Vec<String>,
    turn_start: Option<Timestamp>,
    turn_model: Option<String>,
    open_calls: HashMap<String, (usize, usize)>,
    queued: Vec<(String, String)>,
    seen_users: HashSet<String>,
    pushed: usize,
}

fn seconds(ts: Option<i64>) -> Option<Timestamp> {
    ts.map(|ms| ms as f64 / 1000.0)
}

fn blocks(value: &Value, key: &str) -> Vec<Value> {
    value
        .get(key)
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default()
}

fn edit_diff(input: &Map<String, Value>) -> Vec<DiffLine> {
    let part = |key: &str, kind: DiffKind| -> Vec<DiffLine> {
        match input.get(key).and_then(Value::as_str) {
            Some(text) if !text.is_empty() => text
                .split('\n')
                .take(DIFF_ROWS)
                .map(|line| DiffLine {
                    kind,
                    text: line.to_string(),
                    number: None,
                })
                .collect(),
            _ => Vec::new(),
        }
    };
    let mut out = part("old_string", DiffKind::Remove);
    out.extend(part("new_string", DiffKind::Add));
    out
}

impl Parser {
    fn reviewed(&mut self, value: &Value) {
        let state = str_of(value, "state").unwrap_or("");
        let auto = &mut self.facts.auto;
        match state {
            "allow" => auto.allowed += 1,
            "deny" => auto.denied += 1,
            "ask" => auto.asked += 1,
            _ => return,
        }
        let text = |key: &str| str_of(value, key).unwrap_or("").to_string();
        auto.calls.push(AutoCall {
            tool: text("tool"),
            detail: text("detail"),
            state: state.to_string(),
            reason: text("reason"),
            model: text("model"),
        });
        if auto.calls.len() > AUTO_CALLS_KEPT {
            auto.calls.remove(0);
        }
    }

    pub fn new() -> Parser {
        Parser::default()
    }

    pub fn consume(&mut self, line: &[u8]) {
        LineParser::consume(self, line);
    }

    pub fn conversation(&self) -> Conversation {
        self.around(self.items.clone())
    }

    pub fn hand_over(&mut self) -> Conversation {
        let mut items = std::mem::take(&mut self.items);
        held::tighten(&mut items);
        self.around(items)
    }

    pub fn take_back(&mut self, items: Vec<ChatItem>) {
        self.items = items;
    }

    fn around(&self, items: Vec<ChatItem>) -> Conversation {
        let mut c = Conversation {
            items,
            facts: self.facts.clone(),
            tasks: self.tasks.clone(),
            turn_start: self.turn_start,
            queued: self.queued.iter().map(|(_, text)| text.clone()).collect(),
            ..Conversation::default()
        };
        c.facts.files = self.files.clone();
        if self.turn_start.is_some() {
            if let Some((item, call)) = self.open_calls.values().max() {
                if let Some(ChatItem {
                    kind: ItemKind::Tools(calls),
                    ..
                }) = c.items.get(*item)
                {
                    c.activity = calls.get(*call).map(|c| c.title.clone());
                }
            }
        }
        c
    }

    fn push(&mut self, id: String, kind: ItemKind, date: Option<Timestamp>) {
        self.items.push(ChatItem { id, kind, date });
        self.pushed += 1;
        if self.items.len() > MAX_ITEMS {
            self.trim();
        }
    }

    fn trim(&mut self) {
        let drop = self.items.len().saturating_sub(KEEP_ITEMS);
        self.items.drain(..drop);
        self.open_calls.retain(|_, (item, _)| *item >= drop);
        for (item, _) in self.open_calls.values_mut() {
            *item -= drop;
        }
    }

    fn notice(&mut self, id: String, text: &str, symbol: &str, date: Option<Timestamp>) {
        self.push(id, ItemKind::notice(text, symbol), date);
    }

    fn user(&mut self, value: &Value, ts: Option<i64>) {
        let id = str_of(value, "id").unwrap_or("").to_string();
        self.queued.retain(|(queued, _)| *queued != id);
        if self.seen_users.len() >= MAX_ITEMS {
            self.seen_users.clear();
        }
        if !id.is_empty() && !self.seen_users.insert(id.clone()) {
            return;
        }
        let text = str_of(value, "text").unwrap_or("").to_string();
        let images = blocks(value, "attachments")
            .iter()
            .filter(|b| str_of(b, "type") == Some("image"))
            .count();
        if text.trim().is_empty() && images == 0 {
            return;
        }
        let id = if id.is_empty() {
            format!("user-{}", self.pushed)
        } else {
            id
        };
        self.push(
            id,
            ItemKind::User {
                text,
                images,
                merged: false,
                pastes: Vec::new(),
            },
            seconds(ts),
        );
    }

    fn assistant(&mut self, value: &Value, ts: Option<i64>) {
        let id = str_of(value, "id").unwrap_or("a").to_string();
        let date = seconds(ts);
        for (n, block) in blocks(value, "blocks").iter().enumerate() {
            match str_of(block, "type") {
                Some("text") => {
                    let text = str_of(block, "text").unwrap_or("").trim().to_string();
                    if !text.is_empty() {
                        self.push(format!("{id}#{n}"), ItemKind::Assistant { text }, date);
                    }
                }
                Some("thinking") => {
                    let text = str_of(block, "text").unwrap_or("").trim().to_string();
                    if !text.is_empty() {
                        self.push(
                            format!("{id}#{n}"),
                            ItemKind::Thinking { seconds: 0.0, text },
                            date,
                        );
                    }
                }
                Some("tool_use") => self.tool_use(block, date),
                _ => {}
            }
        }
    }

    fn tool_use(&mut self, block: &Value, date: Option<Timestamp>) {
        let Some(id) = str_of(block, "id") else {
            return;
        };
        let name = str_of(block, "name").unwrap_or("Tool");
        let empty = Map::new();
        let input = block
            .get("input")
            .and_then(Value::as_object)
            .unwrap_or(&empty);
        let mut call = make_call(id, name, input);
        match name {
            "Edit" => call.diff = edit_diff(input),
            "Write" => {
                call.diff = written_lines(
                    input
                        .get("content")
                        .and_then(Value::as_str)
                        .unwrap_or_default(),
                )
            }
            "Ask" => {
                let question = input.get("question").and_then(Value::as_str).unwrap_or("");
                call.kind = ToolKind::Ask;
                call.title = one_line(format!("Asked you: {question}"));
            }
            "TodoWrite" => {
                if let Some(todos) = input.get("todos").and_then(Value::as_array) {
                    self.tasks = todos
                        .iter()
                        .enumerate()
                        .map(|(i, t)| TaskEntry {
                            id: i.to_string(),
                            subject: str_of(t, "content").unwrap_or("").to_string(),
                            status: str_of(t, "status")
                                .and_then(TaskStatus::parse)
                                .unwrap_or(TaskStatus::Pending),
                        })
                        .collect();
                }
            }
            _ => {}
        }
        if call.kind == ToolKind::Shell {
            self.facts.commands += 1;
        }
        if matches!(call.kind, ToolKind::Edit | ToolKind::Write) {
            if let Some(path) = input.get("file_path").and_then(Value::as_str) {
                if self.files.len() < MAX_FILES && !self.files.iter().any(|f| f == path) {
                    self.files.push(path.to_string());
                }
            }
        }
        let call_id = id.to_string();
        let last = self.items.len().saturating_sub(1);
        if let Some(ChatItem {
            kind: ItemKind::Tools(calls),
            ..
        }) = self.items.last_mut()
        {
            calls.push(call);
            let at = (last, calls.len() - 1);
            self.open_calls.insert(call_id, at);
        } else {
            self.push(
                format!("tools-{call_id}"),
                ItemKind::Tools(vec![call]),
                date,
            );
            self.open_calls.insert(call_id, (self.items.len() - 1, 0));
        }
    }

    fn tool_result(&mut self, value: &Value) {
        let Some(call_id) = str_of(value, "call") else {
            return;
        };
        let Some((item, index)) = self.open_calls.remove(call_id) else {
            return;
        };
        let Some(ItemKind::Tools(calls)) = self.items.get_mut(item).map(|i| &mut i.kind) else {
            return;
        };
        let Some(call) = calls.get_mut(index) else {
            return;
        };
        let error = value.get("error").and_then(Value::as_bool) == Some(true);
        let text = result_text(value.get("content"));
        call.finished = true;
        call.is_error = error;
        call.output = clip(&text, None);
        if matches!(call.kind, ToolKind::Edit | ToolKind::Write) && !error {
            call.output = None;
        }
    }

    fn usage(&mut self, value: &Value) {
        let n = |key: &str| value.get(key).map_or(0, count_of);
        self.facts.input_tokens = self.facts.input_tokens.saturating_add(n("input"));
        self.facts.output_tokens = self.facts.output_tokens.saturating_add(n("output"));
        self.facts.cached_tokens = self.facts.cached_tokens.saturating_add(n("cached"));
        self.facts.context_tokens = n("input").saturating_add(n("output"));
        if n("window") > 0 {
            self.facts.context_window = n("window");
        }
        if let Some(model) = str_of(value, "model").filter(|m| !m.is_empty()) {
            self.facts.model = Some(model.to_string());
        }
    }

    fn turn_end(&mut self, value: &Value, ts: Option<i64>) {
        let date = seconds(ts);
        let turn = value.get("turn").map_or(0, count_of);
        let spent = self
            .turn_start
            .zip(date)
            .map_or(0.0, |(start, end)| (end - start).max(0.0));
        let model = self.turn_model.clone();
        self.push(
            format!("end-{turn}"),
            ItemKind::TurnEnd {
                seconds: spent,
                model,
            },
            date,
        );
        self.facts.turns += 1;
        self.turn_start = None;
        self.open_calls.clear();
        let reason = str_of(value, "reason").unwrap_or("done");
        let said = match reason {
            "interrupted" => Some(("Stopped".to_string(), "stop.circle")),
            "error" => Some((
                str_of(value, "error")
                    .filter(|e| !e.is_empty())
                    .unwrap_or("The request failed.")
                    .to_string(),
                "exclamationmark.triangle",
            )),
            "max_steps" => Some(("Stopped at the step limit".to_string(), "stop.circle")),
            "loop" => Some((
                "Stopped: the agent kept repeating itself".to_string(),
                "stop.circle",
            )),
            "budget" => Some(("Stopped at the token budget".to_string(), "stop.circle")),
            _ => None,
        };
        if let Some((text, symbol)) = said {
            self.notice(format!("stop-{turn}"), &text, symbol, date);
        }
    }
}

impl LineParser for Parser {
    fn consume(&mut self, line: &[u8]) {
        let Some(map) = parse_object(line) else {
            return;
        };
        let value = Value::Object(map);
        let ts = value.get("ts").and_then(Value::as_i64);
        match str_of(&value, "t") {
            Some("meta") => {
                if self.facts.model.is_none() {
                    self.facts.model = str_of(&value, "model").map(String::from);
                }
                if self.facts.mode.is_none() {
                    self.facts.mode = str_of(&value, "mode")
                        .filter(|m| !m.is_empty())
                        .map(String::from);
                }
            }
            Some("queued") => {
                let id = str_of(&value, "id").unwrap_or("").to_string();
                let text = str_of(&value, "text").unwrap_or("").to_string();
                if !text.trim().is_empty()
                    && self.queued.len() < MAX_QUEUED
                    && !self.queued.iter().any(|(q, _)| *q == id)
                {
                    self.queued.push((id, text));
                }
            }
            Some("user") => self.user(&value, ts),
            Some("dropped") => {
                let id = str_of(&value, "id").unwrap_or("");
                self.queued.retain(|(queued, _)| queued != id);
            }
            Some("turn_start") => {
                self.turn_start = Some(seconds(ts).unwrap_or(0.0));
                self.turn_model = str_of(&value, "model").map(String::from);
                if let Some(model) = &self.turn_model {
                    self.facts.model = Some(model.clone());
                }
            }
            Some("assistant") => self.assistant(&value, ts),
            Some("tool_result") => self.tool_result(&value),
            Some("usage") => self.usage(&value),
            Some("turn_end") => self.turn_end(&value, ts),
            Some("compaction") => {
                let id = format!("compaction-{}", self.pushed);
                self.notice(
                    id,
                    "Conversation compacted",
                    "rectangle.compress.vertical",
                    seconds(ts),
                );
            }
            Some("note") => {
                let text = str_of(&value, "text").unwrap_or("").trim();
                if !text.is_empty() {
                    let id = format!("note-{}", self.pushed);
                    self.notice(id, text, "info.circle", seconds(ts));
                }
            }
            Some("permission") => {
                if str_of(&value, "by") == Some("reviewer") {
                    self.reviewed(&value);
                }
                if str_of(&value, "state") == Some("unanswered") {
                    let tool = str_of(&value, "tool").unwrap_or("A tool");
                    let reason = str_of(&value, "reason").unwrap_or("");
                    let id = format!("unanswered-{}", self.pushed);
                    self.notice(id, &format!("{tool}: {reason}"), "hand.raised", seconds(ts));
                }
                if str_of(&value, "state") == Some("deny") {
                    let tool = str_of(&value, "tool").unwrap_or("A tool");
                    let text = match str_of(&value, "reason").filter(|r| !r.is_empty()) {
                        Some(reason) => format!("{tool} was denied: {reason}"),
                        None => format!("{tool} was denied"),
                    };
                    let id = format!("deny-{}", self.pushed);
                    self.notice(id, &text, "hand.raised", seconds(ts));
                }
            }
            Some("config") => {
                if let Some(model) = str_of(&value, "model").filter(|m| !m.is_empty()) {
                    self.facts.model = Some(model.to_string());
                }
                if let Some(effort) = str_of(&value, "effort").filter(|e| !e.is_empty()) {
                    self.facts.effort = Some(effort.to_string());
                }
                if let Some(mode) = str_of(&value, "mode").filter(|m| !m.is_empty()) {
                    self.facts.mode = Some(mode.to_string());
                }
            }
            _ => {}
        }
    }
}

fn cursors() -> &'static Cursors<Parser, Arc<Conversation>> {
    static CURSORS: OnceLock<Cursors<Parser, Arc<Conversation>>> = OnceLock::new();
    CURSORS.get_or_init(|| {
        Cursors::chat_handing_over(
            30,
            |p: &mut Parser| Arc::new(p.hand_over()),
            |p, shown| p.take_back(held::items(shown)),
        )
        .skipping_lines_over(MAX_LINE_BYTES, LONG_LINE_SCAN)
        .weighing(limits::current().agent_bytes, held::bytes)
    })
}

pub(crate) fn held() -> (usize, usize) {
    cursors().held()
}

pub(crate) fn held_rows() -> (usize, usize) {
    latest::held()
}

pub fn read_shared(path: &str) -> Arc<Conversation> {
    cursors().read(path).unwrap_or_default()
}

pub fn read(path: &str) -> Conversation {
    (*read_shared(path)).clone()
}

pub fn is_current(path: &str) -> bool {
    cursors().is_current(path)
}

pub fn parse(text: &str) -> Conversation {
    let mut parser = Parser::new();
    for line in text.lines() {
        parser.consume(line.as_bytes());
    }
    parser.conversation()
}
