use crate::transcript::codex::stamped::{Stamp, Stamped};
use serde_json::Value;
use std::collections::HashMap;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

const FIRST_WINDOW: u64 = 262_144;
const LAST_WINDOW: u64 = 4_194_304;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Tail {
    pub turn_open: bool,
    pub waiting: Option<String>,
    pub asked: bool,
    pub title: Option<String>,
    pub last_ts: i64,
    pub model: Option<String>,
    pub mode: Option<String>,
    pub effort: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    Working,
    NeedsYou,
    Stopped,
    Idle,
}

pub fn state(tail: &Tail, lease_held: bool) -> State {
    if tail.turn_open {
        if !lease_held {
            State::Stopped
        } else if tail.waiting.is_some() {
            State::NeedsYou
        } else {
            State::Working
        }
    } else if tail.asked {
        State::NeedsYou
    } else {
        State::Idle
    }
}

pub fn tail(path: &str) -> Tail {
    static KEPT: Stamped<Tail> = Stamped::new();
    match Stamp::of(Path::new(path)) {
        Some(stamp) => KEPT.get(path, stamp, || read_tail(path)),
        None => Tail::default(),
    }
}

fn read_tail(path: &str) -> Tail {
    let Ok(mut file) = File::open(path) else {
        return Tail::default();
    };
    let Ok(size) = file.seek(SeekFrom::End(0)) else {
        return Tail::default();
    };
    let mut window = FIRST_WINDOW;
    loop {
        let from = size.saturating_sub(window);
        let Some((found, saw_turn)) = scan(&mut file, from, size - from) else {
            return Tail::default();
        };
        if saw_turn || from == 0 || window >= LAST_WINDOW {
            return found;
        }
        window *= 4;
    }
}

pub(super) fn scan(file: &mut File, from: u64, len: u64) -> Option<(Tail, bool)> {
    file.seek(SeekFrom::Start(from)).ok()?;
    let mut bytes = Vec::new();
    file.by_ref()
        .take(len.min(LAST_WINDOW))
        .read_to_end(&mut bytes)
        .ok()?;
    let mut lines = bytes.split(|&b| b == b'\n');
    if from > 0 {
        lines.next();
    }
    let mut tail = Tail::default();
    let mut calls: HashMap<String, String> = HashMap::new();
    let mut order: Vec<String> = Vec::new();
    let mut saw_turn = false;
    for line in lines.filter(|l| !l.is_empty()) {
        let Ok(value) = serde_json::from_slice::<Value>(line) else {
            continue;
        };
        if let Some(ts) = value.get("ts").and_then(Value::as_i64) {
            tail.last_ts = ts;
        }
        let text = |key: &str| value.get(key).and_then(Value::as_str);
        match text("t") {
            Some("turn_start") => {
                saw_turn = true;
                tail.turn_open = true;
                tail.asked = false;
            }
            Some("turn_end") => {
                saw_turn = true;
                tail.turn_open = false;
                tail.asked = text("reason") == Some("ask");
                calls.clear();
                order.clear();
            }
            Some("permission") => {
                if let Some(call) = text("call") {
                    if text("state") == Some("waiting") {
                        calls.insert(call.to_string(), text("tool").unwrap_or("").to_string());
                        order.retain(|c| c != call);
                        order.push(call.to_string());
                    } else {
                        calls.remove(call);
                        order.retain(|c| c != call);
                    }
                }
            }
            Some("tool_result") => {
                if let Some(call) = text("call") {
                    calls.remove(call);
                    order.retain(|c| c != call);
                }
            }
            Some("config") => {
                for (key, slot) in [
                    ("model", &mut tail.model),
                    ("mode", &mut tail.mode),
                    ("effort", &mut tail.effort),
                ] {
                    if let Some(word) = text(key).filter(|w| !w.is_empty()) {
                        *slot = Some(word.to_string());
                    }
                }
            }
            Some("title") => {
                if let Some(title) = text("text").filter(|t| !t.trim().is_empty()) {
                    tail.title = Some(title.to_string());
                }
            }
            _ => {}
        }
    }
    tail.waiting = order.last().and_then(|call| calls.get(call).cloned());
    Some((tail, saw_turn))
}
