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
    chat_tail_bytes, inode_of, region_fits_budget, tail_window, LONG_LINE_SCAN, PARSED_BYTES,
};
use crate::transcript::util::{date_field, parse_object, str_of};
use serde_json::{Map, Value};
use std::collections::{HashMap, HashSet};
use std::fs::{self, File};
use std::io::{self, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;
use std::time::SystemTime;

const HEAD_ANCHOR: usize = 256;
const TAIL_ANCHOR: usize = 4096;

pub(super) fn is_sidechain(obj: &Value) -> bool {
    obj.get("isSidechain").and_then(Value::as_bool) == Some(true)
}

pub(super) fn apply_notifications(line: &[u8], finished: &mut HashMap<String, String>) {
    if has(line, b"<task-notification>") {
        apply_notifications_known(line, finished);
    }
}

fn apply_notifications_known(line: &[u8], finished: &mut HashMap<String, String>) {
    if let Ok(text) = std::str::from_utf8(line) {
        for (id, status) in notification_statuses(&text.replace("\\/", "/")) {
            finished.insert(id, status);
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

#[derive(Clone, Copy)]
enum LineHint {
    MaybeNote,
    HasNote,
}

impl ShellsState {
    fn might_matter(&self, line: &[u8]) -> Option<LineHint> {
        if !self.has_messages || has(line, b"tool_use") || has(line, b"tool_result") {
            return Some(LineHint::MaybeNote);
        }
        has(line, b"<task-notification>").then_some(LineHint::HasNote)
    }

    fn consume(&mut self, line: &[u8]) {
        if line.len() > MAX_LINE {
            return;
        }
        let Some(hint) = self.might_matter(line) else {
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
        match hint {
            LineHint::MaybeNote => apply_notifications(line, &mut self.finished),
            LineHint::HasNote => apply_notifications_known(line, &mut self.finished),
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

#[derive(Clone, Default, PartialEq, Eq)]
struct Anchor {
    head: Vec<u8>,
    tail: Vec<u8>,
}

fn read_anchor(path: &str, offset: u64) -> io::Result<(Anchor, u64)> {
    if offset == 0 {
        return Ok((Anchor::default(), 0));
    }
    let mut file = File::open(path)?;
    if offset <= TAIL_ANCHOR as u64 {
        let mut tail = vec![0u8; offset as usize];
        file.read_exact(&mut tail)?;
        return Ok((
            Anchor {
                head: Vec::new(),
                tail,
            },
            offset,
        ));
    }
    let mut head = vec![0u8; HEAD_ANCHOR];
    file.read_exact(&mut head)?;
    let tail_start = offset - TAIL_ANCHOR as u64;
    file.seek(SeekFrom::Start(tail_start))?;
    let mut tail = vec![0u8; TAIL_ANCHOR];
    file.read_exact(&mut tail)?;
    Ok((Anchor { head, tail }, (HEAD_ANCHOR + TAIL_ANCHOR) as u64))
}

#[derive(Clone)]
struct EarlierCache {
    inode: u64,
    size: u64,
    modified: SystemTime,
    budget: u64,
    has_messages: bool,
    finished: HashMap<String, String>,
}

struct Counts {
    read: u64,
    parsed: u64,
}

fn scan_fresh(path: &str, size: u64, budget: u64) -> io::Result<(ShellsState, u64, Counts)> {
    let (start, cut, looked) = tail_window(path, size, budget, LONG_LINE_SCAN, MAX_LINE);
    let mut state = ShellsState::default();
    let done = scan_lines(path, start, size, cut, MAX_LINE, |line| {
        if let Line::Whole(bytes) = line {
            state.consume(bytes);
        }
    })?;
    Ok((
        state,
        start + done.span,
        Counts {
            read: looked + done.span,
            parsed: done.parsed,
        },
    ))
}

fn resolve_open(
    path: &str,
    state: &ShellsState,
    budget: u64,
    prev_earlier: &HashMap<String, EarlierCache>,
) -> (Vec<BackgroundShell>, HashMap<String, EarlierCache>, Counts) {
    let mut counts = Counts { read: 0, parsed: 0 };
    if state.shells.is_empty() {
        return (Vec::new(), HashMap::new(), counts);
    }
    if state.has_messages {
        return (
            open_in(&state.shells, &state.finished),
            HashMap::new(),
            counts,
        );
    }
    let before = continued::earlier(path);
    if before.is_empty() {
        return (
            open_in(&state.shells, &state.finished),
            HashMap::new(),
            counts,
        );
    }
    let mut next_earlier = HashMap::new();
    let mut earlier_maps = Vec::new();
    for earlier_path in before.iter().rev() {
        let Ok(meta) = fs::metadata(earlier_path) else {
            continue;
        };
        let Ok(modified) = meta.modified() else {
            continue;
        };
        let inode = inode_of(&meta);
        let size = meta.len();
        let entry = if let Some(cached) = prev_earlier.get(earlier_path).filter(|c| {
            c.inode == inode && c.size == size && c.modified == modified && c.budget == budget
        }) {
            cached.clone()
        } else {
            let Ok((earlier, _, scanned)) = scan_fresh(earlier_path, size, budget) else {
                continue;
            };
            counts.read += scanned.read;
            counts.parsed += scanned.parsed;
            EarlierCache {
                inode,
                size,
                modified,
                budget,
                has_messages: earlier.has_messages,
                finished: earlier.finished,
            }
        };
        let messages = entry.has_messages;
        earlier_maps.push(entry.finished.clone());
        next_earlier.insert(earlier_path.clone(), entry);
        if messages {
            break;
        }
    }
    let mut finished = HashMap::new();
    for map in earlier_maps.into_iter().rev() {
        finished.extend(map);
    }
    finished.extend(state.finished.clone());
    (open_in(&state.shells, &finished), next_earlier, counts)
}

struct Entry {
    inode: u64,
    modified: SystemTime,
    size: u64,
    offset: u64,
    budget: u64,
    anchor: Anchor,
    state: ShellsState,
    earlier: HashMap<String, EarlierCache>,
    open: Vec<BackgroundShell>,
}

struct Prev {
    offset: u64,
    size: u64,
    anchor: Anchor,
    state: ShellsState,
    earlier: HashMap<String, EarlierCache>,
    open: Vec<BackgroundShell>,
}

#[derive(Default)]
pub struct OpenShellsReader {
    entries: Mutex<HashMap<PathBuf, Entry>>,
    read_bytes: AtomicU64,
    parsed_bytes: AtomicU64,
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
            read_bytes: AtomicU64::new(0),
            parsed_bytes: AtomicU64::new(0),
            budget: Some(budget),
        }
    }

    pub fn read_bytes(&self) -> u64 {
        self.read_bytes.load(Ordering::Relaxed)
    }

    pub fn parsed_bytes(&self) -> u64 {
        self.parsed_bytes.load(Ordering::Relaxed)
    }

    fn count(&self, counts: Counts) {
        if counts.read > 0 {
            self.read_bytes.fetch_add(counts.read, Ordering::Relaxed);
        }
        if counts.parsed > 0 {
            self.parsed_bytes
                .fetch_add(counts.parsed, Ordering::Relaxed);
            PARSED_BYTES.fetch_add(counts.parsed, Ordering::Relaxed);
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
        let meta = fs::metadata(path)?;
        let modified = meta.modified()?;
        let size = meta.len();
        let inode = inode_of(&meta);
        let budget = self.budget();

        let prev = {
            let entries = self.entries.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(entry) = entries.get(Path::new(path)) {
                if entry.inode == inode
                    && entry.budget == budget
                    && entry.size == size
                    && entry.modified == modified
                    && entry.offset <= size
                {
                    return Ok(entry.open.clone());
                }
                let candidate = entry.inode == inode
                    && entry.budget == budget
                    && size >= entry.size
                    && entry.offset <= size;
                candidate.then(|| Prev {
                    offset: entry.offset,
                    size: entry.size,
                    anchor: entry.anchor.clone(),
                    state: entry.state.clone(),
                    earlier: entry.earlier.clone(),
                    open: entry.open.clone(),
                })
            } else {
                None
            }
        };

        let mut total = Counts { read: 0, parsed: 0 };
        let prev = match prev {
            Some(prev) => {
                let (current, checked) = read_anchor(path, prev.offset)?;
                total.read += checked;
                if current == prev.anchor {
                    Some(prev)
                } else {
                    None
                }
            }
            None => None,
        };

        if let Some(prev) = &prev {
            if size == prev.size && prev.offset == size {
                self.count(total);
                let mut entries = self.entries.lock().unwrap_or_else(|e| e.into_inner());
                if let Some(entry) = entries.get_mut(Path::new(path)) {
                    if entry.inode == inode
                        && entry.budget == budget
                        && entry.size == size
                        && entry.offset == size
                    {
                        entry.modified = modified;
                    }
                }
                return Ok(prev.open.clone());
            }
        }

        let follows = prev.as_ref().is_some_and(|p| {
            if size - p.offset <= budget {
                return true;
            }
            let (fits, looked) =
                region_fits_budget(path, p.offset, size, budget, LONG_LINE_SCAN, MAX_LINE);
            total.read += looked;
            fits
        });

        let (state, offset, anchor, prev_earlier) = if follows {
            if let Some(prev) = prev {
                let mut state = prev.state;
                let done = scan_lines(path, prev.offset, size, false, MAX_LINE, |line| {
                    if let Line::Whole(bytes) = line {
                        state.consume(bytes);
                    }
                })?;
                total.read += done.span;
                total.parsed += done.parsed;
                let offset = prev.offset + done.span;
                let anchor = if offset == prev.offset {
                    prev.anchor
                } else {
                    let (a, read) = read_anchor(path, offset)?;
                    total.read += read;
                    a
                };
                (state, offset, anchor, prev.earlier)
            } else {
                let (state, offset, scanned) = scan_fresh(path, size, budget)?;
                total.read += scanned.read;
                total.parsed += scanned.parsed;
                let (anchor, read) = read_anchor(path, offset)?;
                total.read += read;
                (state, offset, anchor, HashMap::new())
            }
        } else {
            let (state, offset, scanned) = scan_fresh(path, size, budget)?;
            total.read += scanned.read;
            total.parsed += scanned.parsed;
            let (anchor, read) = read_anchor(path, offset)?;
            total.read += read;
            (state, offset, anchor, HashMap::new())
        };

        let (open, earlier, resolved) = resolve_open(path, &state, budget, &prev_earlier);
        total.read += resolved.read;
        total.parsed += resolved.parsed;
        self.count(total);

        let mut entries = self.entries.lock().unwrap_or_else(|e| e.into_inner());
        entries.insert(
            PathBuf::from(path),
            Entry {
                inode,
                modified,
                size,
                offset,
                budget,
                anchor,
                state,
                earlier,
                open: open.clone(),
            },
        );
        Ok(open)
    }

    pub fn cached(&self, path: &str) -> Option<Vec<BackgroundShell>> {
        let entries = self.entries.lock().unwrap_or_else(|e| e.into_inner());
        entries.get(Path::new(path)).map(|e| e.open.clone())
    }

    pub fn retain(&self, keep: &HashSet<&str>) {
        let mut entries = self.entries.lock().unwrap_or_else(|e| e.into_inner());
        let keep: HashSet<&Path> = keep.iter().map(Path::new).collect();
        entries.retain(|path, _| keep.contains(path.as_path()));
    }
}

pub fn open_shells(path: &str) -> Vec<BackgroundShell> {
    OpenShellsReader::new().read(path).unwrap_or_default()
}
