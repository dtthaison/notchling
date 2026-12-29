use super::join::is_message_item;
use super::tools::{make_call, result_text};
use super::user::user_item;
use super::MAX_LINE;
use crate::transcript::continued;
use crate::transcript::glance::has;
use crate::transcript::model::{BackgroundShell, Conversation, Timestamp, ToolKind};
use crate::transcript::scan::{scan_lines, Line};
use crate::transcript::shells;
use crate::transcript::subagents::{notification_statuses, result_end, resume_end};
use crate::transcript::tail::{
    chat_tail_bytes, inode_of, region_fits_budget, tail_window, LONG_LINE_SCAN,
};
use crate::transcript::util::{date_field, parse_object, str_of};
use serde_json::{Map, Value};
use std::collections::{HashMap, HashSet};
use std::fs;
use std::io;
use std::sync::Mutex;
use std::time::SystemTime;

pub(super) fn is_sidechain(obj: &Value) -> bool {
    obj.get("isSidechain").and_then(Value::as_bool) == Some(true)
}

pub(super) fn apply_notifications(line: &[u8], finished: &mut HashMap<String, String>) {
    if has(line, b"<task-notification>") {
        if let Ok(text) = std::str::from_utf8(line) {
            for (id, status) in notification_statuses(&text.replace("\\/", "/")) {
                finished.insert(id, status);
            }
        }
    }
}

pub(super) fn apply_result_ends(
    stops: &mut shells::Stops,
    tool_use_id: Option<&str>,
    is_error: bool,
    result: Option<&Value>,
    finished: &mut HashMap<String, String>,
) {
    if let Some((ids, ended)) = result_end(tool_use_id, is_error, result) {
        for id in ids {
            finished.insert(id.to_string(), ended.to_string());
        }
    }
    if let Some((agent, word)) = resume_end(is_error, result) {
        finished.insert(agent.to_string(), word.to_string());
    }
    stops.result(tool_use_id, is_error, finished);
}

pub(super) fn push_shell(
    shells: &mut Vec<BackgroundShell>,
    text: &str,
    command: &str,
    title: &str,
    description: &str,
    date: Option<Timestamp>,
) {
    if let Some(launch) = shells::launch(text) {
        if !shells.iter().any(|s| s.id == launch.id) {
            shells.push(BackgroundShell {
                id: launch.id,
                command: command.to_string(),
                title: title.to_string(),
                output_path: launch.path,
                description: description.to_string(),
                started: date,
            });
        }
    }
}

pub(super) fn queued_command_prompt(attachment: &Value) -> Option<(String, usize)> {
    if str_of(attachment, "type") != Some("queued_command")
        || str_of(attachment, "commandMode").unwrap_or("prompt") != "prompt"
    {
        return None;
    }
    let mut text = str_of(attachment, "prompt").unwrap_or("").to_string();
    let mut images = 0;
    if let Some(blocks) = attachment.get("prompt").and_then(Value::as_array) {
        text = blocks
            .iter()
            .filter_map(|b| str_of(b, "text"))
            .collect::<Vec<_>>()
            .join("\n\n");
        images = blocks
            .iter()
            .filter(|b| str_of(b, "type") == Some("image"))
            .count();
    }
    Some((text, images))
}

pub fn open_shells_of(conversation: &Conversation) -> Vec<BackgroundShell> {
    open_in(&conversation.shells, &conversation.finished_agents)
}

pub(super) fn open_in(
    shells: &[BackgroundShell],
    finished: &HashMap<String, String>,
) -> Vec<BackgroundShell> {
    shells
        .iter()
        .filter(|s| !s.output_path.is_empty() && !finished.contains_key(&s.id))
        .cloned()
        .collect()
}

#[derive(Clone)]
struct PendingShell {
    command: String,
    title: String,
    description: String,
}

#[derive(Clone, Default)]
struct ShellsState {
    shells: Vec<BackgroundShell>,
    finished: HashMap<String, String>,
    pending_shells: HashMap<String, PendingShell>,
    stops: HashMap<String, String>,
    has_messages: bool,
}

impl ShellsState {
    fn might_matter(&self, line: &[u8]) -> Option<Option<bool>> {
        if !self.has_messages || has(line, b"tool_use") || has(line, b"tool_result") {
            return Some(None);
        }
        if has(line, b"<task-notification>") {
            return Some(Some(true));
        }
        has(line, b"\\u").then_some(None)
    }

    fn consume(&mut self, line: &[u8]) {
        if line.len() > MAX_LINE {
            return;
        }
        let Some(known_note) = self.might_matter(line) else {
            return;
        };
        let Some(map) = parse_object(line) else {
            return;
        };
        let obj = Value::Object(map);
        let Some(kind) = str_of(&obj, "type") else {
            return;
        };
        if is_sidechain(&obj) {
            return;
        }
        if known_note != Some(false) {
            apply_notifications(line, &mut self.finished);
        }
        let date = date_field(&obj);
        match kind {
            "assistant" => self.assistant(&obj),
            "user" => self.user(&obj, date),
            "system" => {
                if !self.has_messages
                    && str_of(&obj, "subtype") == Some("local_command")
                    && str_of(&obj, "content")
                        .and_then(|t| user_item(t, 0))
                        .is_some_and(|k| is_message_item(&k))
                {
                    self.has_messages = true;
                }
            }
            "attachment" if !self.has_messages => {
                if let Some((text, images)) = obj.get("attachment").and_then(queued_command_prompt)
                {
                    if user_item(&text, images).is_some_and(|k| is_message_item(&k)) {
                        self.has_messages = true;
                    }
                }
            }
            _ => {}
        }
        self.prune_finished();
    }

    fn assistant(&mut self, obj: &Value) {
        let Some(blocks) = obj
            .get("message")
            .and_then(|m| m.get("content"))
            .and_then(Value::as_array)
        else {
            return;
        };
        let empty = Map::new();
        for block in blocks {
            match str_of(block, "type") {
                Some("text") => {
                    if !self.has_messages && !str_of(block, "text").unwrap_or("").trim().is_empty()
                    {
                        self.has_messages = true;
                    }
                }
                Some("tool_use") => {
                    let Some(id) = str_of(block, "id") else {
                        continue;
                    };
                    let name = str_of(block, "name").unwrap_or("Tool");
                    let input = block
                        .get("input")
                        .and_then(Value::as_object)
                        .unwrap_or(&empty);
                    let mut stops = shells::Stops::default();
                    stops.call(id, name, input);
                    if let Some(target) = stops.take(id) {
                        self.stops.insert(id.to_string(), target);
                    }
                    let call = make_call(id, name, input);
                    if call.kind == ToolKind::Shell {
                        self.pending_shells.insert(
                            id.to_string(),
                            PendingShell {
                                command: call.input,
                                title: call.title,
                                description: call.description,
                            },
                        );
                    }
                }
                _ => {}
            }
        }
    }

    fn user(&mut self, obj: &Value, date: Option<Timestamp>) {
        if obj.get("isMeta").and_then(Value::as_bool) == Some(true) {
            return;
        }
        let Some(message) = obj.get("message").filter(|m| m.is_object()) else {
            return;
        };
        if obj.get("isCompactSummary").and_then(Value::as_bool) == Some(true) {
            return;
        }
        let result = obj.get("toolUseResult").filter(|r| r.is_object());
        if let Some(text) = str_of(message, "content") {
            if !self.has_messages && user_item(text, 0).is_some_and(|k| is_message_item(&k)) {
                self.has_messages = true;
            }
            return;
        }
        let Some(blocks) = message.get("content").and_then(Value::as_array) else {
            return;
        };
        let mut text = String::new();
        let mut images = 0;
        for block in blocks {
            match str_of(block, "type") {
                Some("tool_result") => self.tool_result(block, result, date),
                Some("text") if !self.has_messages => {
                    if !text.is_empty() {
                        text.push_str("\n\n");
                    }
                    text.push_str(str_of(block, "text").unwrap_or(""));
                }
                Some("image") if !self.has_messages => images += 1,
                _ => {}
            }
        }
        if !self.has_messages
            && (!text.is_empty() || images > 0)
            && user_item(&text, images).is_some_and(|k| is_message_item(&k))
        {
            self.has_messages = true;
        }
    }

    fn tool_result(&mut self, block: &Value, result: Option<&Value>, date: Option<Timestamp>) {
        let tool_use_id = str_of(block, "tool_use_id");
        let is_error = block.get("is_error").and_then(Value::as_bool) == Some(true);
        let mut stops = shells::Stops::default();
        if let Some((id, target)) = tool_use_id.and_then(|id| self.stops.remove_entry(id)) {
            stops.restore(id, target);
        }
        apply_result_ends(
            &mut stops,
            tool_use_id,
            is_error,
            result,
            &mut self.finished,
        );
        let Some(pending) = tool_use_id.and_then(|id| self.pending_shells.remove(id)) else {
            return;
        };
        let text = result_text(block.get("content"));
        push_shell(
            &mut self.shells,
            &text,
            &pending.command,
            &pending.title,
            &pending.description,
            date,
        );
    }

    fn prune_finished(&mut self) {
        if self.shells.is_empty() || self.finished.is_empty() {
            return;
        }
        let finished = &self.finished;
        self.shells.retain(|s| !finished.contains_key(&s.id));
    }
}

fn scan_fresh(path: &str, size: u64, budget: u64) -> io::Result<(ShellsState, u64)> {
    let (start, cut, _) = tail_window(path, size, budget, LONG_LINE_SCAN, MAX_LINE);
    let mut state = ShellsState::default();
    let done = scan_lines(path, start, size, cut, MAX_LINE, |line| {
        if let Line::Whole(bytes) = line {
            state.consume(bytes);
        }
    })?;
    Ok((state, start + done.span))
}

fn resolve_open(path: &str, state: &ShellsState, budget: u64) -> Vec<BackgroundShell> {
    if state.shells.is_empty() {
        return Vec::new();
    }
    if state.has_messages {
        return open_in(&state.shells, &state.finished);
    }
    let before = continued::earlier(path);
    if before.is_empty() {
        return open_in(&state.shells, &state.finished);
    }
    let mut earlier_states = Vec::new();
    for earlier_path in before.iter().rev() {
        let Ok(meta) = fs::metadata(earlier_path) else {
            continue;
        };
        let Ok((earlier, _)) = scan_fresh(earlier_path, meta.len(), budget) else {
            continue;
        };
        let messages = earlier.has_messages;
        earlier_states.push(earlier);
        if messages {
            break;
        }
    }
    let mut finished = HashMap::new();
    for earlier in earlier_states.into_iter().rev() {
        finished.extend(earlier.finished);
    }
    finished.extend(state.finished.clone());
    open_in(&state.shells, &finished)
}

struct Entry {
    inode: u64,
    modified: SystemTime,
    size: u64,
    offset: u64,
    budget: u64,
    state: ShellsState,
    open: Vec<BackgroundShell>,
}

#[derive(Default)]
pub struct OpenShellsReader {
    entries: Mutex<HashMap<String, Entry>>,
    #[cfg(test)]
    budget: Option<u64>,
}

impl OpenShellsReader {
    pub fn new() -> OpenShellsReader {
        OpenShellsReader::default()
    }

    #[cfg(test)]
    pub(super) fn with_budget(budget: u64) -> OpenShellsReader {
        OpenShellsReader {
            entries: Mutex::new(HashMap::new()),
            budget: Some(budget),
        }
    }

    fn budget(&self) -> u64 {
        #[cfg(test)]
        if let Some(budget) = self.budget {
            return budget;
        }
        chat_tail_bytes()
    }

    pub fn read(&self, path: &str) -> io::Result<Vec<BackgroundShell>> {
        let meta = match fs::metadata(path) {
            Ok(meta) => meta,
            Err(err) if err.kind() == io::ErrorKind::NotFound => {
                let mut entries = self.entries.lock().unwrap_or_else(|e| e.into_inner());
                entries.remove(path);
                return Ok(Vec::new());
            }
            Err(err) => return Err(err),
        };
        let modified = meta.modified()?;
        let size = meta.len();
        let inode = inode_of(&meta);
        let budget = self.budget();

        let prev = {
            let entries = self.entries.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(entry) = entries.get(path) {
                if entry.inode == inode
                    && entry.budget == budget
                    && entry.size == size
                    && entry.modified == modified
                    && entry.offset <= size
                {
                    return Ok(entry.open.clone());
                }
                let follows = entry.inode == inode
                    && entry.budget == budget
                    && size > entry.size
                    && entry.offset <= size
                    && (size - entry.offset <= budget
                        || region_fits_budget(
                            path,
                            entry.offset,
                            size,
                            budget,
                            LONG_LINE_SCAN,
                            MAX_LINE,
                        )
                        .0);
                follows.then(|| (entry.offset, entry.state.clone()))
            } else {
                None
            }
        };

        let (state, offset) = match prev {
            Some((offset, mut state)) => {
                let done = scan_lines(path, offset, size, false, MAX_LINE, |line| {
                    if let Line::Whole(bytes) = line {
                        state.consume(bytes);
                    }
                })?;
                (state, offset + done.span)
            }
            None => scan_fresh(path, size, budget)?,
        };

        let open = resolve_open(path, &state, budget);
        let mut entries = self.entries.lock().unwrap_or_else(|e| e.into_inner());
        entries.insert(
            path.to_string(),
            Entry {
                inode,
                modified,
                size,
                offset,
                budget,
                state,
                open: open.clone(),
            },
        );
        Ok(open)
    }

    pub fn cached(&self, path: &str) -> Option<Vec<BackgroundShell>> {
        let entries = self.entries.lock().unwrap_or_else(|e| e.into_inner());
        entries.get(path).map(|e| e.open.clone())
    }

    pub fn retain(&self, keep: &HashSet<&str>) {
        let mut entries = self.entries.lock().unwrap_or_else(|e| e.into_inner());
        entries.retain(|path, _| keep.contains(path.as_str()));
    }
}

pub fn open_shells(path: &str) -> Vec<BackgroundShell> {
    OpenShellsReader::new().read(path).unwrap_or_default()
}
