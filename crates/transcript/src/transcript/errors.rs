use super::model::Timestamp;
use super::tail::{read_lines, MAX_LINE_BYTES};
use super::util::{date_field, json_sorted, parse_object, str_of};
use serde_json::Value;
use std::collections::HashSet;

pub const NETWORK_KINDS: [&str; 3] = [
    "connection_failed",
    "request_timeout",
    "stream_idle_timeout",
];
pub const SLEPT_KIND: &str = "computer_slept";
const WIDE_TAIL: u64 = 4_000_000;

#[derive(Debug, Clone, PartialEq)]
pub struct LimitHit {
    pub id: String,
    pub at: Option<Timestamp>,
    pub text: String,
}

fn user_or_assistant(line: &str) -> Option<Value> {
    if line.len() > MAX_LINE_BYTES {
        return None;
    }
    said(line)
}

fn said(line: &str) -> Option<Value> {
    let obj = Value::Object(parse_object(line.as_bytes())?);
    matches!(str_of(&obj, "type"), Some("user" | "assistant")).then_some(obj)
}

pub fn limit_hit_in_file(path: &str) -> Option<LimitHit> {
    let lines = read_lines(path, 200_000).ok()?;
    for line in lines.iter().rev() {
        let Some(obj) = user_or_assistant(line) else {
            continue;
        };
        if obj.get("isApiErrorMessage").and_then(Value::as_bool) != Some(true)
            || str_of(&obj, "error") != Some("rate_limit")
        {
            return None;
        }
        let id = str_of(&obj, "uuid")?.to_string();
        let content = obj.get("message").and_then(|m| m.get("content"));
        let text = match content {
            Some(Value::String(s)) => s.clone(),
            Some(Value::Array(blocks)) => blocks
                .iter()
                .filter_map(|b| str_of(b, "text"))
                .collect::<Vec<_>>()
                .join("\n"),
            _ => String::new(),
        };
        if !(text.starts_with("You've hit your") || text.starts_with("You\u{2019}ve hit your")) {
            return None;
        }
        return Some(LimitHit {
            id,
            at: date_field(&obj),
            text,
        });
    }
    None
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NetworkCut {
    pub id: String,
    pub at_ms: Option<i64>,
    pub worked_at_ms: Option<i64>,
}

fn is_api_error(obj: &Value) -> bool {
    obj.get("isApiErrorMessage").and_then(Value::as_bool) == Some(true)
}

fn at_ms(obj: &Value) -> Option<i64> {
    date_field(obj).map(|at| (at * 1000.0) as i64)
}

fn failed(result: &Value) -> bool {
    result.get("is_error").and_then(Value::as_bool) == Some(true)
}

fn last_work_ms(newest_first: impl Iterator<Item = Value>) -> Option<i64> {
    let mut cut = true;
    for obj in newest_first {
        if obj.get("isSidechain").and_then(Value::as_bool) == Some(true) {
            continue;
        }
        let message = obj.get("message");
        if str_of(&obj, "type") == Some("user") {
            let content = message.and_then(|m| m.get("content"));
            let results: Vec<&Value> = content
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .filter(|item| str_of(item, "type") == Some("tool_result"))
                .collect();
            if results.iter().any(|result| !failed(result)) {
                return at_ms(&obj);
            }
            cut = cut && !results.is_empty();
            continue;
        }
        if is_api_error(&obj) {
            cut = true;
        } else if !cut && message.and_then(|m| str_of(m, "model")) != Some("<synthetic>") {
            return at_ms(&obj);
        }
    }
    None
}

fn last_and_work(path: &str, tail: u64) -> Option<(Value, Option<i64>)> {
    let lines = read_lines(path, tail).ok()?;
    let mut newest_first = lines.iter().rev();
    let last = newest_first.find_map(|line| user_or_assistant(line))?;
    let worked = last_work_ms(newest_first.filter_map(|line| said(line)));
    Some((last, worked))
}

pub fn network_cut_in_file(path: &str) -> Option<NetworkCut> {
    let (last, worked) = last_and_work(path, 200_000)?;
    let network = str_of(&last, "apiError").is_some_and(|kind| NETWORK_KINDS.contains(&kind));
    if !network || !is_api_error(&last) {
        return None;
    }
    Some(NetworkCut {
        id: str_of(&last, "uuid")?.to_string(),
        at_ms: at_ms(&last),
        worked_at_ms: worked.or_else(|| last_and_work(path, WIDE_TAIL)?.1),
    })
}

pub fn sleep_cut_in_file(path: &str) -> Option<String> {
    let lines = read_lines(path, 200_000).ok()?;
    let (line, last) = lines
        .iter()
        .rev()
        .find_map(|line| Some((line, user_or_assistant(line)?)))?;
    let slept = str_of(&last, "streamCutCause") == Some("stream_suspended")
        || str_of(&last, "apiError") == Some(SLEPT_KIND)
        || line.contains("went to sleep mid-response");
    if !is_api_error(&last) || !slept {
        return None;
    }
    str_of(&last, "uuid").map(String::from)
}

pub fn tool_finished(tool: &str, input: &Value, path: &str) -> bool {
    let wanted = json_sorted(input, false);
    let Ok(lines) = read_lines(path, 500_000) else {
        return false;
    };
    let mut call: Option<String> = None;
    let mut finished = HashSet::new();
    for line in lines.iter().filter(|l| l.len() <= MAX_LINE_BYTES) {
        let Some(map) = parse_object(line.as_bytes()) else {
            continue;
        };
        let obj = Value::Object(map);
        let Some(content) = obj
            .get("message")
            .and_then(|m| m.get("content"))
            .and_then(Value::as_array)
        else {
            continue;
        };
        for item in content {
            match str_of(item, "type") {
                Some("tool_use")
                    if str_of(item, "name") == Some(tool)
                        && item.get("input").map(|i| json_sorted(i, false)).as_deref()
                            == Some(&wanted) =>
                {
                    call = str_of(item, "id").map(String::from);
                }
                Some("tool_result") => {
                    if let Some(id) = str_of(item, "tool_use_id") {
                        finished.insert(id.to_string());
                    }
                }
                _ => {}
            }
        }
    }
    call.is_some_and(|id| finished.contains(&id))
}
