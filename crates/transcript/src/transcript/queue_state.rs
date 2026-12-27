use super::message::Message;
use super::restart::{carries_result, flag};
use super::sent::{
    attachment_text, entry_matches, image_blocks, names, said, squeezed, took_prompt, Queue,
};
use super::typed::typed_prompt;
use super::util::{parse_object, str_of};
use super::window::read_window;
use crate::sessions::iso::parse_iso_ms;
use serde_json::Value;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct QueueState {
    pub waiting: Vec<String>,
    pub unknown: u32,
}

impl QueueState {
    pub fn listed(&self, message: &Message) -> usize {
        self.waiting
            .iter()
            .filter(|entry| entry_matches(message, entry))
            .count()
    }
}

fn prompt_like(entry: &str) -> bool {
    typed_prompt(&Value::Null, entry)
}

fn user_line(queue: &mut Queue, obj: &Value) {
    let text = said(obj);
    let images = image_blocks(obj.pointer("/message/content"));
    if text.trim().is_empty() && images == 0 {
        return;
    }
    if !took_prompt(obj, &text, images) {
        queue.other_line(&text);
        return;
    }
    let mut batch = std::mem::take(&mut queue.batch);
    if batch.len() > 1 {
        if squeezed(&text) == squeezed(&batch.join("\n")) {
            return;
        }
        batch.clear();
    }
    let listed = queue.waiting.iter().position(|e| names(e, &text));
    let Some(first) = batch.first() else {
        queue.forget_waiting(listed);
        return;
    };
    if names(first, &text) {
        return;
    }
    match listed {
        Some(at) => {
            queue.waiting.remove(at);
            queue.waiting.insert(0, first.clone());
        }
        None => queue.forget_waiting(None),
    }
}

fn is_known_operation(obj: &Value) -> bool {
    matches!(
        str_of(obj, "operation"),
        Some("enqueue" | "dequeue" | "remove" | "popAll")
    )
}

struct Replayed {
    queue: Queue,
    unknown: u32,
    lost: Vec<String>,
}

fn replay(
    path: &str,
    since_ms: Option<i64>,
    mut each: impl FnMut(&Queue, &Value, bool),
) -> Option<Replayed> {
    let window = read_window(path).ok()?;
    let mut queue = Queue::default();
    let mut unknown = 0;
    let mut lost = Vec::new();
    let mut before = since_ms;
    for line in &window.lines {
        let Some(map) = parse_object(line.as_bytes()) else {
            continue;
        };
        let obj = Value::Object(map);
        let written = || str_of(&obj, "timestamp").and_then(parse_iso_ms);
        if before.is_some_and(|since| written().is_some_and(|at| at >= since)) {
            (before, unknown, lost) = (None, 0, queue.end());
        }
        let set_aside =
            flag(&obj, "isSidechain") || flag(&obj, "isMeta") || flag(&obj, "isCompactSummary");
        if set_aside {
            continue;
        }
        match str_of(&obj, "type") {
            Some("queue-operation") => {
                if is_known_operation(&obj) {
                    queue.operation(&obj);
                } else {
                    unknown += 1;
                }
            }
            Some("user") if carries_result(&obj) => queue.delivered_in_result(&obj),
            Some("user") => user_line(&mut queue, &obj),
            Some("system") if str_of(&obj, "subtype") == Some("turn_duration") => {
                queue.turn_end();
            }
            Some("system") if str_of(&obj, "subtype") == Some("local_command") => {
                queue.other_line(str_of(&obj, "content").unwrap_or_default());
            }
            Some("attachment")
                if obj.pointer("/attachment/type").and_then(Value::as_str)
                    == Some("queued_command") =>
            {
                match attachment_text(&obj) {
                    Some((text, _)) => queue.taken_in_turn(&text),
                    None => unknown += 1,
                }
            }
            _ => {}
        }
        each(&queue, &obj, before.is_some());
    }
    if before.is_some() {
        (unknown, lost) = (0, queue.end());
    }
    Some(Replayed {
        queue,
        unknown,
        lost,
    })
}

pub fn queue_state(path: &str) -> Option<QueueState> {
    queue_state_since(path, None)
}

pub fn queue_state_since(path: &str, since_ms: Option<i64>) -> Option<QueueState> {
    let Replayed { queue, unknown, .. } = replay(path, since_ms, |_, _, _| {})?;
    let waiting = queue
        .waiting
        .into_iter()
        .filter(|entry| prompt_like(entry))
        .collect();
    Some(QueueState { waiting, unknown })
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Listing {
    pub waits: bool,
    pub lost: bool,
    pub again: bool,
    pub left_ms: Option<i64>,
}

pub fn queue_lists(path: &str, message: &Message, since_ms: Option<i64>) -> Option<Listing> {
    let mut listing = Listing::default();
    let count = |entries: &[String]| {
        let ours = entries.iter().filter(|e| entry_matches(message, e));
        ours.count()
    };
    let mut stood = 0;
    let end = replay(path, since_ms, |queue, line, old| {
        let entries = count(&queue.waiting);
        if listing.waits && entries == 0 && count(&queue.batch) > 0 {
            listing.left_ms = str_of(line, "timestamp").and_then(parse_iso_ms);
        }
        listing.waits = entries > 0;
        if str_of(line, "operation") == Some("enqueue")
            && str_of(line, "content").is_some_and(|text| entry_matches(message, text))
        {
            match old {
                true => stood = entries,
                false => listing.again = since_ms.is_some(),
            }
        }
    })?;
    listing.waits = count(&end.queue.waiting) > 0;
    let left = count(&end.lost);
    listing.lost = !listing.waits && !listing.again && left > 0 && left >= stood;
    Some(listing)
}

#[cfg(test)]
#[path = "queue_state_tests.rs"]
mod tests;
