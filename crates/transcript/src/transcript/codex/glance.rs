use super::back;
use super::fork::own_start;
use super::Parser;
use crate::transcript::glance::{
    has, has_step, peek_from as peek_with, widen_from, Peeked, TailParser, CAP,
};
use crate::transcript::model::Conversation;
use crate::transcript::util::{count_of, parse_object, str_of};
use serde_json::Value;
use std::fs::File;

const FAR: u64 = 16 * 1024 * 1024;
const SHORT_BYTES: usize = 64 * 1024;

fn held(line: &[u8]) -> Option<u64> {
    if !has(line, b"token_count") {
        return None;
    }
    let obj = Value::Object(parse_object(line)?);
    let payload = obj.get("payload").filter(|p| p.is_object())?;
    if str_of(&obj, "type") != Some("event_msg") || str_of(payload, "type") != Some("token_count") {
        return None;
    }
    let last = payload
        .get("info")
        .filter(|i| i.is_object())?
        .get("last_token_usage")
        .filter(|t| t.is_object())?;
    let n = |k: &str| last.get(k).map_or(0, count_of);
    Some(n("input_tokens").saturating_add(n("output_tokens")))
}

#[derive(Default)]
struct Far {
    context: Option<u64>,
    recent: Option<Conversation>,
}

fn past_long_lines(path: &str, steps: bool) -> Far {
    let floor = own_start(path);
    let mut context = None;
    let mut short: Vec<Vec<u8>> = Vec::new();
    let mut taken = 0;
    let read = File::open(path).and_then(|mut file| {
        let size = file.metadata()?.len();
        if size.saturating_sub(floor) <= CAP {
            return Ok(size);
        }
        back::lines(&mut file, floor, size, FAR, |line| {
            if line.whole {
                context = context.or_else(|| held(line.head));
                if steps && taken < SHORT_BYTES {
                    taken += line.head.len();
                    short.push(line.head.to_vec());
                }
            }
            context.is_none() || (steps && taken < SHORT_BYTES)
        })
    });
    if read.is_err() {
        return Far::default();
    }
    let lines: Vec<&[u8]> = short.iter().rev().map(Vec::as_slice).collect();
    Far {
        context,
        recent: Some(tail(&lines)).filter(has_step),
    }
}

pub fn context_tokens(path: &str) -> Option<u64> {
    widen_from(path, own_start(path), |window| {
        let found = window.lines().into_iter().rev().find_map(held);
        (found, found.is_some())
    })
    .flatten()
    .or_else(|| past_long_lines(path, false).context)
}

fn tail(lines: &[&[u8]]) -> Conversation {
    let mut parser = Parser::new();
    for line in lines {
        parser.consume(line);
    }
    parser.conversation()
}

pub fn recent(path: &str) -> Option<Conversation> {
    let near = widen_from(path, own_start(path), |window| {
        let conversation = tail(&window.lines());
        let done = has_step(&conversation);
        (conversation, done)
    })?;
    if has_step(&near) {
        return Some(near);
    }
    Some(past_long_lines(path, true).recent.unwrap_or(near))
}

pub fn peek(path: &str, with_recent: bool) -> Option<Peeked> {
    let mut peeked = peek_with(
        path,
        own_start(path),
        held,
        with_recent.then_some(tail as TailParser),
    )?;
    let stepless = with_recent && !peeked.recent.as_ref().is_some_and(has_step);
    if peeked.context.is_none() || stepless {
        let far = past_long_lines(path, stepless);
        peeked.context = peeked.context.or(far.context);
        if stepless && far.recent.is_some() {
            peeked.recent = far.recent;
        }
    }
    Some(peeked)
}
