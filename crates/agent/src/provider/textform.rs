use super::ToolCall;
use serde_json::{Map, Value};

const THINK_OPEN: &str = "<think>";
const THINK_CLOSE: &str = "</think>";
const OPENERS: [(&str, &str); 2] = [
    ("<tool_call>", "</tool_call>"),
    ("<function=", "</function>"),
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

pub struct Splitter {
    mode: Mode,
    buf: String,
    current: String,
    segments: Vec<String>,
    trim_next: bool,
}

impl Splitter {
    pub fn new() -> Splitter {
        Splitter {
            mode: Mode::Normal,
            buf: String::new(),
            current: String::new(),
            segments: Vec::new(),
            trim_next: false,
        }
    }

    pub fn push(&mut self, text: &str, out: &mut Vec<Piece>) {
        self.buf.push_str(text);
        self.drain(false, out);
    }

    pub fn finish(&mut self, out: &mut Vec<Piece>) -> Vec<String> {
        self.drain(true, out);
        if !self.current.is_empty() {
            self.segments.push(std::mem::take(&mut self.current));
        }
        std::mem::take(&mut self.segments)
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
                    let found = std::iter::once((THINK_OPEN, 0usize))
                        .chain(OPENERS.iter().enumerate().map(|(i, (o, _))| (*o, i + 1)))
                        .filter_map(|(tag, kind)| self.buf.find(tag).map(|at| (at, tag, kind)))
                        .min_by_key(|(at, _, _)| *at);
                    if let Some((at, tag, kind)) = found {
                        let before: String = self.buf[..at].to_string();
                        self.emit(&before, false, out);
                        if kind == 0 {
                            self.buf.drain(..at + tag.len());
                            self.mode = Mode::Think;
                        } else {
                            self.buf.drain(..at);
                            self.mode = Mode::Call(OPENERS[kind - 1].1);
                        }
                        continue;
                    }
                    let keep = if last {
                        0
                    } else {
                        let mut tags = vec![THINK_OPEN];
                        tags.extend(OPENERS.iter().map(|(o, _)| *o));
                        held_back(&self.buf, &tags)
                    };
                    let cut = self.buf.len() - keep;
                    let shown: String = self.buf[..cut].to_string();
                    self.buf.drain(..cut);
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
                        self.segments.push(std::mem::take(&mut self.current));
                        self.mode = Mode::Normal;
                        self.trim_next = true;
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

fn held_back(buf: &str, tags: &[&str]) -> usize {
    let mut best = 0;
    for tag in tags {
        for len in (1..tag.len()).rev() {
            if len > buf.len() || len <= best {
                continue;
            }
            if buf.is_char_boundary(buf.len() - len) && buf.ends_with(&tag[..len]) {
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
        match parse_segment(segment) {
            Some((name, raw_arguments)) => {
                calls.push(ToolCall {
                    id: format!("call_t{}", first_index + calls.len()),
                    name,
                    raw_arguments,
                });
            }
            None => rejected.push(segment.clone()),
        }
    }
    (calls, rejected)
}

fn between<'a>(text: &'a str, open: &str, close: &str) -> &'a str {
    let start = text.find(open).map_or(0, |i| i + open.len());
    let rest = &text[start..];
    match rest.rfind(close) {
        Some(end) => &rest[..end],
        None => rest,
    }
}

fn parse_segment(segment: &str) -> Option<(String, String)> {
    if let Some(at) = segment.find("<function=") {
        return parse_xml(&segment[at..]);
    }
    let inner = between(segment, "<tool_call>", "</tool_call>").trim();
    match repair_json(inner) {
        Some(value) => {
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
    }
}

fn quoted_after(text: &str, key: &str) -> Option<String> {
    let rest = &text[text.find(key)? + key.len()..];
    let rest = rest.trim_start().strip_prefix(':')?.trim_start();
    let rest = rest.strip_prefix('"')?;
    let end = rest.find('"')?;
    let name = &rest[..end];
    (!name.is_empty()).then(|| name.to_string())
}

fn parse_xml(text: &str) -> Option<(String, String)> {
    let rest = text.strip_prefix("<function=")?;
    let end = rest.find('>')?;
    let name = rest[..end].trim().to_string();
    if name.is_empty() {
        return None;
    }
    let mut body = &rest[end + 1..];
    let mut args = Map::new();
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
                let stop = value_part.find("</function>").unwrap_or(value_part.len());
                (&value_part[..stop], &value_part[stop..])
            }
        };
        let value = value.strip_prefix('\n').unwrap_or(value);
        let value = value.strip_suffix('\n').unwrap_or(value);
        args.insert(key, Value::String(value.to_string()));
        body = next;
    }
    Some((name, Value::Object(args).to_string()))
}

pub fn repair_json(text: &str) -> Option<Value> {
    let trimmed = strip_fence(text.trim());
    if let Ok(v) = serde_json::from_str::<Value>(trimmed) {
        return Some(v);
    }
    let mut source = trimmed.to_string();
    if !source.contains('"') {
        source = source.replace('\'', "\"");
    }
    let fixed = fix_syntax(&source);
    serde_json::from_str::<Value>(&fixed).ok()
}

fn strip_fence(text: &str) -> &str {
    let Some(rest) = text.strip_prefix("```") else {
        return text;
    };
    let rest = rest.split_once('\n').map_or(rest, |(_, body)| body);
    rest.trim_end().strip_suffix("```").unwrap_or(rest).trim()
}

fn fix_syntax(source: &str) -> String {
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
    if in_string {
        out.push('"');
    }
    while let Some(closer) = stack.pop() {
        out.push(closer);
    }
    out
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
