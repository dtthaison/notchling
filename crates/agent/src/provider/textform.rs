use super::quoting::Quoting;
use super::ToolCall;
use serde_json::{Map, Value};

const THINK_OPEN: &str = "<think>";
const THINK_CLOSE: &str = "</think>";
const DSML_OPEN: &str = "<｜DSML｜";
const DSML_SHUT: &str = "</｜DSML｜";
pub const FEW_CHARS: usize = 200;
const OPENERS: [(&str, &str); 10] = [
    ("<tool_call>", "</tool_call>"),
    ("<function=", "</function>"),
    ("<｜DSML｜ calls>", "</｜DSML｜ calls>"),
    ("<｜DSML｜calls>", "</｜DSML｜calls>"),
    ("<｜DSML｜ tool_calls>", "</｜DSML｜ tool_calls>"),
    ("<｜DSML｜tool_calls>", "</｜DSML｜tool_calls>"),
    ("<｜DSML｜ function_calls>", "</｜DSML｜ function_calls>"),
    ("<｜DSML｜function_calls>", "</｜DSML｜function_calls>"),
    ("<｜DSML｜ invoke ", "</｜DSML｜ invoke>"),
    ("<｜DSML｜invoke ", "</｜DSML｜invoke>"),
];

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Piece {
    Text(String),
    Reasoning(String),
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    Normal,
    Think,
    Call(&'static str),
}

enum Next {
    Tag(usize, &'static str, usize, Quoting),
    Wait(usize),
    Nothing,
}

pub struct Splitter {
    mode: Mode,
    buf: String,
    current: String,
    segments: Vec<String>,
    trim_next: bool,
    seen: Quoting,
    mid_line: bool,
    quotes: bool,
}

impl Splitter {
    pub fn new() -> Splitter {
        Splitter {
            mode: Mode::Normal,
            buf: String::new(),
            current: String::new(),
            segments: Vec::new(),
            trim_next: false,
            seen: Quoting::default(),
            mid_line: false,
            quotes: true,
        }
    }

    pub fn push(&mut self, text: &str, out: &mut Vec<Piece>) {
        self.buf.push_str(text);
        self.drain(false, out);
    }

    pub fn finish(&mut self, out: &mut Vec<Piece>) -> Vec<String> {
        self.drain(true, out);
        while matches!(self.mode, Mode::Call(_)) && is_prose(&self.current, self.mid_line) {
            self.reopen(out);
            self.drain(true, out);
        }
        if !self.current.is_empty() {
            self.segments.push(std::mem::take(&mut self.current));
        }
        std::mem::take(&mut self.segments)
    }

    fn reopen(&mut self, out: &mut Vec<Piece>) {
        let mut less_than = std::mem::take(&mut self.current);
        self.buf.insert_str(0, &less_than.split_off(1));
        self.mode = Mode::Normal;
        self.seen.read(&less_than);
        self.emit(&less_than, false, out);
    }

    fn next_tag(&self, last: bool) -> Next {
        let mut seen = self.seen.clone();
        let (mut read, mut from) = (0, 0);
        loop {
            let found = std::iter::once((THINK_OPEN, 0usize))
                .chain(OPENERS.iter().enumerate().map(|(i, (o, _))| (*o, i + 1)))
                .filter_map(|(tag, kind)| {
                    let at = self.buf[from..].find(tag)?;
                    Some((from + at, tag, kind))
                })
                .min_by_key(|(at, _, _)| *at);
            let Some((at, tag, kind)) = found else {
                return Next::Nothing;
            };
            seen.read(&self.buf[read..at]);
            read = at;
            let quoted = match kind {
                0 => Some(false),
                _ if !self.quotes => Some(false),
                _ => seen.quoted(&self.buf[at..], last),
            };
            match quoted {
                Some(false) => return Next::Tag(at, tag, kind, seen),
                Some(true) => from = at + 1,
                None => return Next::Wait(at),
            }
        }
    }

    fn emit(&mut self, text: &str, reasoning: bool, out: &mut Vec<Piece>) {
        let mut text = text;
        if !reasoning && self.trim_next {
            text = text.trim_start();
            if !text.is_empty() {
                self.trim_next = false;
            }
        }
        if text.is_empty() {
            return;
        }
        out.push(if reasoning {
            Piece::Reasoning(text.to_string())
        } else {
            Piece::Text(text.to_string())
        });
    }

    fn drain(&mut self, last: bool, out: &mut Vec<Piece>) {
        loop {
            match self.mode {
                Mode::Normal => {
                    let keep = match self.next_tag(last) {
                        Next::Tag(at, tag, kind, seen) => {
                            let before: String = self.buf[..at].to_string();
                            self.emit(&before, false, out);
                            if kind == 0 {
                                self.buf.drain(..at + tag.len());
                                self.mode = Mode::Think;
                            } else {
                                self.mid_line = seen.mid_line();
                                self.buf.drain(..at);
                                self.mode = Mode::Call(OPENERS[kind - 1].1);
                            }
                            self.seen = seen;
                            continue;
                        }
                        Next::Wait(at) => self.buf.len() - at,
                        Next::Nothing if last => 0,
                        Next::Nothing => {
                            let mut tags = vec![THINK_OPEN];
                            tags.extend(OPENERS.iter().map(|(o, _)| *o));
                            held_back(&self.buf, &tags)
                        }
                    };
                    let cut = self.buf.len() - keep;
                    let shown: String = self.buf[..cut].to_string();
                    self.buf.drain(..cut);
                    self.seen.read(&shown);
                    self.emit(&shown, false, out);
                    return;
                }
                Mode::Think => {
                    if let Some(at) = self.buf.find(THINK_CLOSE) {
                        let inner: String = self.buf[..at].to_string();
                        self.emit(&inner, true, out);
                        self.buf.drain(..at + THINK_CLOSE.len());
                        self.mode = Mode::Normal;
                        self.trim_next = true;
                        continue;
                    }
                    let keep = if last {
                        0
                    } else {
                        held_back(&self.buf, &[THINK_CLOSE])
                    };
                    let cut = self.buf.len() - keep;
                    let inner: String = self.buf[..cut].to_string();
                    self.buf.drain(..cut);
                    self.emit(&inner, true, out);
                    return;
                }
                Mode::Call(close) => {
                    if let Some(at) = self.buf.find(close) {
                        let end = at + close.len();
                        self.current.push_str(&self.buf[..end]);
                        self.buf.drain(..end);
                        if is_prose(&self.current, false) {
                            self.reopen(out);
                            continue;
                        }
                        self.segments.push(std::mem::take(&mut self.current));
                        self.mode = Mode::Normal;
                        self.trim_next = true;
                        self.seen = Quoting::default();
                        continue;
                    }
                    let keep = if last {
                        0
                    } else {
                        held_back(&self.buf, &[close])
                    };
                    let cut = self.buf.len() - keep;
                    let inner: String = self.buf[..cut].to_string();
                    self.buf.drain(..cut);
                    self.current.push_str(&inner);
                    return;
                }
            }
        }
    }
}

impl Default for Splitter {
    fn default() -> Splitter {
        Splitter::new()
    }
}

fn has_body(segment: &str) -> bool {
    let rest = segment.split_once('>').map_or("", |(_, rest)| rest);
    let rest = rest.trim_start();
    if let Some(fenced) = rest.strip_prefix("```") {
        let inside = fenced.split_once('\n').map_or("", |(_, inside)| inside);
        return !inside.trim_start().starts_with('<');
    }
    ["{", "<parameter=", "<function=", DSML_OPEN]
        .iter()
        .any(|start| rest.starts_with(start))
}

fn is_prose(segment: &str, unended_mid_line: bool) -> bool {
    let opens_again = || {
        OPENERS
            .iter()
            .any(|(open, _)| segment.match_indices(open).any(|(at, _)| at > 0))
    };
    !has_body(segment) && (unended_mid_line || opens_again())
}

fn held_back(buf: &str, tags: &[&str]) -> usize {
    let mut best = 0;
    for tag in tags {
        for len in (1..tag.len()).rev() {
            if len > buf.len() || len <= best {
                continue;
            }
            if tag.is_char_boundary(len)
                && buf.is_char_boundary(buf.len() - len)
                && buf.ends_with(&tag[..len])
            {
                best = len;
                break;
            }
        }
    }
    best
}

pub fn calls_from(segments: &[String], first_index: usize) -> (Vec<ToolCall>, Vec<String>) {
    let mut calls = Vec::new();
    let mut rejected = Vec::new();
    for segment in segments {
        let parsed = parse_segment(segment);
        if parsed.is_empty() {
            rejected.push(segment.clone());
        }
        for (name, raw_arguments) in parsed {
            calls.push(ToolCall {
                id: format!("call_t{}", first_index + calls.len()),
                name,
                raw_arguments,
            });
        }
    }
    (calls, rejected)
}

pub fn only_a_call(answer: &str) -> bool {
    let mut splitter = Splitter {
        quotes: false,
        ..Splitter::new()
    };
    let mut pieces = Vec::new();
    splitter.push(answer, &mut pieces);
    let segments = splitter.finish(&mut pieces);
    let said: usize = pieces
        .iter()
        .map(|piece| match piece {
            Piece::Text(text) => text.trim().chars().count(),
            Piece::Reasoning(_) => 0,
        })
        .sum();
    let opens = OPENERS
        .iter()
        .any(|(open, _)| answer.trim_start().starts_with(open));
    !segments.is_empty() && said < FEW_CHARS && (opens || !calls_from(&segments, 0).0.is_empty())
}

fn parse_segment(segment: &str) -> Vec<(String, String)> {
    if segment.starts_with(DSML_OPEN) {
        return parse_dsml(segment);
    }
    parse_tagged(segment).into_iter().collect()
}

fn left_open(raw: String) -> String {
    match serde_json::from_str::<Value>(&raw) {
        Ok(Value::Object(_)) => {
            let open = raw.trim_end();
            open.strip_suffix('}').unwrap_or(open).to_string()
        }
        _ if raw.trim().is_empty() => "{".to_string(),
        _ => raw,
    }
}

fn as_sent(raw: String, whole: bool) -> String {
    if whole {
        raw
    } else {
        left_open(raw)
    }
}

fn shuts(text: &str, tag: &str) -> bool {
    text.strip_prefix(DSML_SHUT)
        .is_some_and(|rest| rest.trim_start().starts_with(tag))
}

fn attribute<'a>(head: &'a str, name: &str) -> Option<&'a str> {
    let (_, rest) = head.split_once(&format!("{name}=\""))?;
    Some(rest.split_once('"')?.0)
}

fn dsml_value(body: &str) -> (&str, &str) {
    let shut = body.match_indices(DSML_SHUT).find(|(at, _)| {
        let rest = &body[at + DSML_SHUT.len()..];
        rest.trim_start().starts_with("parameter")
    });
    let end = shut
        .map(|(at, _)| at)
        .or_else(|| body.find(DSML_SHUT))
        .unwrap_or(body.len());
    body.split_at(end)
}

#[derive(Default)]
struct Invoke {
    name: String,
    args: Map<String, Value>,
    ended: bool,
    open_value: bool,
}

fn end_invoke(calls: &mut [Invoke], text: &str) {
    let ends = text
        .match_indices(DSML_SHUT)
        .any(|(at, _)| shuts(&text[at..], "invoke>"));
    if let Some(call) = calls.last_mut() {
        call.ended |= ends;
    }
}

fn parse_dsml(text: &str) -> Vec<(String, String)> {
    let mut calls: Vec<Invoke> = Vec::new();
    let mut rest = text;
    while let Some(at) = rest.find(DSML_OPEN) {
        end_invoke(&mut calls, &rest[..at]);
        let tag = rest[at + DSML_OPEN.len()..].trim_start();
        let Some((head, body)) = tag.split_once('>') else {
            break;
        };
        rest = body;
        let name = attribute(head, "name").filter(|name| !name.is_empty());
        if head.starts_with("invoke") {
            calls.extend(name.map(|name| Invoke {
                name: name.to_string(),
                ..Invoke::default()
            }));
        } else if head.starts_with("parameter") {
            let (value, after) = dsml_value(body);
            rest = after;
            let Some(call) = calls.last_mut() else {
                continue;
            };
            call.open_value |= !shuts(after, "parameter>");
            let Some(key) = name else {
                continue;
            };
            let typed = (attribute(head, "string") == Some("false"))
                .then(|| serde_json::from_str(value.trim()).ok())
                .flatten();
            let value = typed.unwrap_or_else(|| Value::String(value.to_string()));
            call.args.insert(key.to_string(), value);
        }
    }
    end_invoke(&mut calls, rest);
    calls
        .into_iter()
        .map(|call| {
            let raw = Value::Object(call.args).to_string();
            (call.name, as_sent(raw, call.ended && !call.open_value))
        })
        .collect()
}

fn between<'a>(text: &'a str, open: &str, close: &str) -> &'a str {
    let start = text.find(open).map_or(0, |i| i + open.len());
    let rest = &text[start..];
    match rest.rfind(close) {
        Some(end) => &rest[..end],
        None => rest,
    }
}

fn parse_tagged(segment: &str) -> Option<(String, String)> {
    let ends = segment.ends_with("</tool_call>");
    let wrapper_ends = ends || !segment.starts_with("<tool_call>");
    if let Some(at) = segment.find("<function=") {
        let (name, raw, whole) = parse_xml(&segment[at..])?;
        return Some((name, as_sent(raw, whole && wrapper_ends)));
    }
    let inner = between(segment, "<tool_call>", "</tool_call>").trim();
    let read = repaired(inner);
    let whole = ends && read.as_ref().is_some_and(|(_, closed)| !closed);
    let call = match read {
        Some((value, _)) => {
            let name = value
                .get("name")
                .or_else(|| value.get("function"))
                .and_then(Value::as_str)?
                .to_string();
            let args = value
                .get("arguments")
                .or_else(|| value.get("parameters"))
                .cloned()
                .unwrap_or_else(|| Value::Object(Map::new()));
            let raw = match args {
                Value::String(s) => s,
                other => other.to_string(),
            };
            Some((name, raw))
        }
        None => {
            let name = quoted_after(inner, "\"name\"")?;
            Some((name, inner.to_string()))
        }
    };
    call.map(|(name, raw)| (name, as_sent(raw, whole)))
}

fn quoted_after(text: &str, key: &str) -> Option<String> {
    let rest = &text[text.find(key)? + key.len()..];
    let rest = rest.trim_start().strip_prefix(':')?.trim_start();
    let rest = rest.strip_prefix('"')?;
    let end = rest.find('"')?;
    let name = &rest[..end];
    (!name.is_empty()).then(|| name.to_string())
}

fn parse_xml(text: &str) -> Option<(String, String, bool)> {
    let rest = text.strip_prefix("<function=")?;
    let end = rest.find('>')?;
    let name = rest[..end].trim().to_string();
    if name.is_empty() {
        return None;
    }
    let mut body = &rest[end + 1..];
    let mut args = Map::new();
    let mut open_value = false;
    while let Some(at) = body.find("<parameter=") {
        let after = &body[at + "<parameter=".len()..];
        let key_end = after.find('>')?;
        let key = after[..key_end].trim().to_string();
        let value_part = &after[key_end + 1..];
        let (value, next) = match value_part.find("</parameter>") {
            Some(close) => (
                &value_part[..close],
                &value_part[close + "</parameter>".len()..],
            ),
            None => {
                open_value = true;
                let stop = value_part.find("</function>").unwrap_or(value_part.len());
                (&value_part[..stop], &value_part[stop..])
            }
        };
        let value = value.strip_prefix('\n').unwrap_or(value);
        let value = value.strip_suffix('\n').unwrap_or(value);
        args.insert(key, Value::String(value.to_string()));
        body = next;
    }
    let whole = !open_value && body.contains("</function>");
    Some((name, Value::Object(args).to_string(), whole))
}

pub fn repair_json(text: &str) -> Option<Value> {
    repaired(text).map(|(value, _)| value)
}

fn repaired(text: &str) -> Option<(Value, bool)> {
    let trimmed = strip_fence(text.trim());
    if let Ok(v) = serde_json::from_str::<Value>(trimmed) {
        return Some((v, false));
    }
    let mut source = trimmed.to_string();
    if !source.contains('"') {
        source = source.replace('\'', "\"");
    }
    let (fixed, closed) = fix_syntax(&source);
    let value = serde_json::from_str::<Value>(&fixed).ok()?;
    Some((value, closed))
}

fn strip_fence(text: &str) -> &str {
    let Some(rest) = text.strip_prefix("```") else {
        return text;
    };
    let rest = rest.split_once('\n').map_or(rest, |(_, body)| body);
    rest.trim_end().strip_suffix("```").unwrap_or(rest).trim()
}

fn fix_syntax(source: &str) -> (String, bool) {
    let chars: Vec<char> = source.chars().collect();
    let mut out = String::with_capacity(source.len() + 8);
    let mut stack: Vec<char> = Vec::new();
    let mut in_string = false;
    let mut escaped = false;
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        if in_string {
            match c {
                _ if escaped => {
                    escaped = false;
                    out.push(c);
                }
                '\\' => {
                    escaped = true;
                    out.push(c);
                }
                '"' => {
                    in_string = false;
                    out.push(c);
                }
                '\n' => out.push_str("\\n"),
                '\r' => out.push_str("\\r"),
                '\t' => out.push_str("\\t"),
                _ => out.push(c),
            }
        } else {
            match c {
                '"' => {
                    in_string = true;
                    out.push(c);
                }
                '{' => {
                    stack.push('}');
                    out.push(c);
                }
                '[' => {
                    stack.push(']');
                    out.push(c);
                }
                '}' | ']' => {
                    if stack.last() == Some(&c) {
                        stack.pop();
                    }
                    out.push(c);
                }
                ',' => {
                    let next = chars[i + 1..].iter().find(|n| !n.is_whitespace());
                    if !matches!(next, Some('}') | Some(']') | None) {
                        out.push(c);
                    }
                }
                _ => out.push(c),
            }
        }
        i += 1;
    }
    let closed = in_string || !stack.is_empty();
    if in_string {
        out.push('"');
    }
    while let Some(closer) = stack.pop() {
        out.push(closer);
    }
    (out, closed)
}

pub fn schema_error(input: &Value, schema: &Value) -> Option<String> {
    let Some(object) = input.as_object() else {
        return Some("The arguments must be a JSON object.".to_string());
    };
    let properties = schema.get("properties").and_then(Value::as_object)?;
    if let Some(required) = schema.get("required").and_then(Value::as_array) {
        for key in required.iter().filter_map(Value::as_str) {
            let nullable = properties.get(key).is_some_and(|p| allows(p, "null"));
            if !object.contains_key(key) && !nullable {
                return Some(format!("The argument {key} is missing."));
            }
        }
    }
    for (key, value) in object {
        let Some(property) = properties.get(key) else {
            continue;
        };
        if !fits(property, value) {
            return Some(format!(
                "The argument {key} has the wrong type: {}.",
                type_names(property).join(" or ")
            ));
        }
    }
    None
}

pub fn coerce(input: &mut Value, schema: &Value) {
    let (Some(object), Some(properties)) = (
        input.as_object_mut(),
        schema.get("properties").and_then(Value::as_object),
    ) else {
        return;
    };
    for (key, value) in object.iter_mut() {
        let Some(property) = properties.get(key) else {
            continue;
        };
        let Value::String(text) = value else {
            continue;
        };
        if allows(property, "string") {
            continue;
        }
        let wanted = ["integer", "number", "boolean", "array", "object"]
            .iter()
            .any(|t| allows(property, t));
        if !wanted {
            continue;
        }
        if let Ok(parsed) = serde_json::from_str::<Value>(text.trim()) {
            if fits(property, &parsed) {
                *value = parsed;
            }
        }
    }
}

fn type_names(property: &Value) -> Vec<String> {
    match property.get("type") {
        Some(Value::String(t)) => vec![t.clone()],
        Some(Value::Array(list)) => list
            .iter()
            .filter_map(Value::as_str)
            .map(String::from)
            .collect(),
        _ => Vec::new(),
    }
}

fn allows(property: &Value, kind: &str) -> bool {
    type_names(property).iter().any(|t| t == kind)
}

fn fits(property: &Value, value: &Value) -> bool {
    let names = type_names(property);
    if names.is_empty() {
        return true;
    }
    names.iter().any(|t| match t.as_str() {
        "string" => value.is_string(),
        "integer" => value.is_i64() || value.is_u64(),
        "number" => value.is_number(),
        "boolean" => value.is_boolean(),
        "array" => value.is_array(),
        "object" => value.is_object(),
        "null" => value.is_null(),
        _ => true,
    })
}
