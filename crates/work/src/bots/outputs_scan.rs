use notchling_engine::github::token_shape::NEW_SHAPE;
use regex::{Captures, Regex};
use serde::de::{Deserialize, Deserializer, MapAccess, Visitor};
use serde_json::value::{RawValue, Value};
use std::ops::Range;
use std::sync::OnceLock;

pub const MASK: &str = "[masked]";
pub const JSON_CAP: usize = 256 * 1024;
pub const MARKDOWN_CAP: usize = 1024 * 1024;
pub const LOG_CAP: usize = 5 * 1024 * 1024;
pub const MAX_INPUT: usize = 64 * 1024 * 1024;
pub const IMAGE_CAP: usize = 10 * 1024 * 1024;
pub const VIDEO_CAP: usize = 200 * 1024 * 1024;
pub const CUT_MARK: &str = "\n[cut]\n";

pub const JSON_KINDS: [&str; 6] = [
    "spec",
    "verdict",
    "proof",
    "progress",
    "proposals",
    "resume",
];
pub const MARKDOWN_KINDS: [&str; 3] = ["report", "retro", "skill-draft"];
pub const LOG_KINDS: [&str; 1] = ["log"];
pub const IMAGE_KIND: &str = "image";
pub const VIDEO_KIND: &str = "video";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Class {
    Json,
    Markdown,
    Log,
    Image,
    Video,
}

impl Class {
    pub fn cap(self) -> usize {
        match self {
            Class::Json => JSON_CAP,
            Class::Markdown => MARKDOWN_CAP,
            Class::Log => LOG_CAP,
            Class::Image => IMAGE_CAP,
            Class::Video => VIDEO_CAP,
        }
    }

    pub fn binary(self) -> bool {
        matches!(self, Class::Image | Class::Video)
    }

    pub fn input_cap(self) -> usize {
        if self.binary() {
            self.cap()
        } else {
            MAX_INPUT
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Class::Json => "json",
            Class::Markdown => "markdown",
            Class::Log => "log",
            Class::Image => "image",
            Class::Video => "video",
        }
    }

    pub fn mime(self) -> &'static str {
        match self {
            Class::Json => "application/json",
            Class::Markdown => "text/markdown",
            Class::Log => "text/plain",
            Class::Image => "image/png",
            Class::Video => "video/mp4",
        }
    }

    pub fn from_mime(mime: &str) -> Option<Class> {
        match mime {
            "application/json" => Some(Class::Json),
            "text/markdown" => Some(Class::Markdown),
            "text/plain" => Some(Class::Log),
            "image/png" | "image/jpeg" | "image/gif" | "image/webp" => Some(Class::Image),
            "video/mp4" | "video/quicktime" | "video/webm" => Some(Class::Video),
            _ => None,
        }
    }
}

pub fn class_of_kind(kind: &str) -> Option<Class> {
    if JSON_KINDS.contains(&kind) {
        Some(Class::Json)
    } else if MARKDOWN_KINDS.contains(&kind) {
        Some(Class::Markdown)
    } else if LOG_KINDS.contains(&kind) {
        Some(Class::Log)
    } else if kind == IMAGE_KIND {
        Some(Class::Image)
    } else if kind == VIDEO_KIND {
        Some(Class::Video)
    } else {
        None
    }
}

pub fn sniff(class: Class, bytes: &[u8]) -> Option<&'static str> {
    match class {
        Class::Image => {
            if bytes.starts_with(&[0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a]) {
                Some("image/png")
            } else if bytes.starts_with(&[0xff, 0xd8, 0xff]) {
                Some("image/jpeg")
            } else if bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a") {
                Some("image/gif")
            } else if bytes.len() >= 12 && &bytes[..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
                Some("image/webp")
            } else {
                None
            }
        }
        Class::Video => {
            if bytes.len() >= 12 && &bytes[4..8] == b"ftyp" {
                if &bytes[8..12] == b"qt  " {
                    Some("video/quicktime")
                } else {
                    Some("video/mp4")
                }
            } else if bytes.starts_with(&[0x1a, 0x45, 0xdf, 0xa3]) {
                Some("video/webm")
            } else {
                None
            }
        }
        _ => None,
    }
}

const TOKENS: [&str; 12] = [
    r"(?s)-----BEGIN [A-Z0-9 ]*PRIVATE KEY[A-Z0-9 ]*-----.*?(?:-----END [A-Z0-9 ]*PRIVATE KEY[A-Z0-9 ]*-----|\z)",
    r"\bsk-ant-[A-Za-z0-9_-]{16,}",
    r"\bsk-[A-Za-z0-9_-]{20,}",
    NEW_SHAPE,
    r"\bgh[pousr]_[A-Za-z0-9]{20,}(?:[A-Za-z0-9._~+/=-]*[A-Za-z0-9_~+/=-])?",
    r"\bgithub_pat_[A-Za-z0-9_]{20,}(?:[A-Za-z0-9._~+/=-]*[A-Za-z0-9_~+/=-])?",
    r"\bglpat-[A-Za-z0-9_-]{16,}",
    r"\bxox[abprs]-[A-Za-z0-9-]{10,}",
    r"\b(?:AKIA|ASIA)[0-9A-Z]{16}\b",
    r"\bAIza[0-9A-Za-z_-]{30,}",
    r"\bnpm_[A-Za-z0-9]{30,}",
    r"\beyJ[A-Za-z0-9_-]{8,}\.[A-Za-z0-9_-]{8,}\.[A-Za-z0-9_-]{8,}",
];

const RANDOM_PART: usize = 16;
const JSON_DEPTH: usize = 128;
const VIEWS: usize = 8;

const BEARER: &str = r"(?i)\bBearer\s+(?P<token>[A-Za-z0-9._~+/=-]{20,})";

const ASSIGNED: &str = r#"(?i)(?P<name>"?[a-z0-9_-]*(?:api[_-]?key|secret|token|passw(?:or)?d|credential|private[_-]?key)[a-z0-9_-]*"?\s*[:=]\s*)(?P<value>"(?:\\.|[^"\\\n]){4,}"|"[^"\n]{4,}"|'[^'\n]{4,}'|[^\s"',;{}\[\]]{8,})"#;

struct Table {
    tokens: Vec<Regex>,
    inside: Vec<Regex>,
    bearer: Option<Regex>,
    assigned: Option<Regex>,
}

fn table() -> &'static Table {
    static CELL: OnceLock<Table> = OnceLock::new();
    CELL.get_or_init(|| Table {
        tokens: TOKENS.iter().filter_map(|p| Regex::new(p).ok()).collect(),
        inside: TOKENS
            .iter()
            .filter_map(|p| Regex::new(&p.replace(r"\b", "")).ok())
            .collect(),
        bearer: Regex::new(BEARER).ok(),
        assigned: Regex::new(ASSIGNED).ok(),
    })
}

fn masked_already(value: &str) -> bool {
    value
        .trim_matches(|c| c == '"' || c == '\'')
        .starts_with("[masked")
}

fn plain_path(name: &str, value: &str) -> bool {
    let Some(rest) = value.strip_prefix(':').filter(|_| name.ends_with(':')) else {
        return false;
    };
    let word = |part: &str| {
        part.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_')
            && part.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
    };
    let random = |part: &str| {
        part.len() >= RANDOM_PART
            && !part.contains('_')
            && part.chars().any(|c| c.is_ascii_alphabetic())
            && part.chars().any(|c| c.is_ascii_digit())
    };
    rest.split("::").all(|part| word(part) && !random(part))
        && !table().inside.iter().any(|re| re.is_match(rest))
}

fn secret_span(caps: &Captures<'_>) -> Option<Range<usize>> {
    if let Some(token) = caps.name("token") {
        return Some(token.range());
    }
    let Some(value) = caps.name("value") else {
        return caps.get(0).map(|found| found.range());
    };
    let name = caps.name("name").map_or("", |m| m.as_str());
    let held = value.as_str();
    if masked_already(held) || plain_path(name, held) {
        return None;
    }
    if held.starts_with(['"', '\'']) {
        return Some(value.start() + 1..value.end() - 1);
    }
    held.chars()
        .any(|c| c.is_alphabetic())
        .then(|| value.range())
}

fn hex_unit(text: &str) -> Option<u32> {
    let digits = text.strip_prefix('u')?.get(..4)?;
    let hex = digits.bytes().all(|b| b.is_ascii_hexdigit());
    u32::from_str_radix(digits, 16).ok().filter(|_| hex)
}

fn escaped(text: &str) -> Option<(char, &str)> {
    let first = text.chars().next()?;
    let plain = match first {
        '"' | '/' => first,
        'b' => '\u{8}',
        'f' => '\u{c}',
        'n' => '\n',
        'r' => '\r',
        't' => '\t',
        _ => {
            let (high, rest) = (hex_unit(text)?, &text[5..]);
            let next = rest.trim_start_matches('\\');
            let low = hex_unit(next).filter(|_| next.len() < rest.len());
            if let (0xd800..=0xdbff, Some(low @ 0xdc00..=0xdfff)) = (high, low) {
                let both = 0x10000 + ((high - 0xd800) << 10) + (low - 0xdc00);
                return Some((char::from_u32(both)?, &next[5..]));
            }
            return Some((char::from_u32(high).unwrap_or('\u{fffd}'), rest));
        }
    };
    Some((plain, &text[1..]))
}

struct Unit {
    view: Range<usize>,
    from: Range<usize>,
}

fn unescaped(text: &str) -> Option<(String, Vec<Unit>)> {
    let mut out = String::new();
    let mut units = Vec::new();
    let mut rest = text;
    while let Some((before, after)) = rest.split_once('\\') {
        out.push_str(before);
        let from = text.len() - rest.len() + before.len();
        let at = out.len();
        rest = after.trim_start_matches('\\');
        match escaped(rest) {
            Some((c, left)) => {
                out.push(c);
                rest = left;
            }
            None => out.push('\\'),
        }
        units.push(Unit {
            view: at..out.len(),
            from: from..text.len() - rest.len(),
        });
    }
    out.push_str(rest);
    (out != text).then_some((out, units))
}

fn source(units: &[Unit], span: &Range<usize>) -> (Range<usize>, bool) {
    let last = |count: usize| units[..count].last();
    let (start, starts) = match last(units.partition_point(|u| u.view.start <= span.start)) {
        None => (span.start, true),
        Some(u) if span.start < u.view.end => (u.from.start, span.start == u.view.start),
        Some(u) => (u.from.end + (span.start - u.view.end), true),
    };
    let (end, ends) = match last(units.partition_point(|u| u.view.start < span.end)) {
        None => (span.end, true),
        Some(u) if span.end <= u.view.end => (u.from.end, span.end == u.view.end),
        Some(u) => (u.from.end + (span.end - u.view.end), true),
    };
    (start..end, starts && ends)
}

struct Seen {
    text: String,
    layers: Vec<Vec<Unit>>,
}

impl Seen {
    fn at(text: &str, depth: usize) -> Seen {
        let mut seen = Seen {
            text: text.to_string(),
            layers: Vec::new(),
        };
        while seen.layers.len() < depth {
            let Some((next, units)) = unescaped(&seen.text) else {
                break;
            };
            seen.text = next;
            seen.layers.push(units);
        }
        seen
    }

    fn original(&self, text: &str, mut span: Range<usize>) -> Range<usize> {
        let mut exact = true;
        for units in self.layers.iter().rev() {
            let (from, whole) = source(units, &span);
            span = from;
            exact &= whole;
        }
        if exact {
            span
        } else {
            lines(text, span)
        }
    }
}

fn lines(text: &str, span: Range<usize>) -> Range<usize> {
    let start = text[..span.start].rfind('\n').map_or(0, |at| at + 1);
    let end = text[span.end..]
        .find('\n')
        .map_or(text.len(), |at| span.end + at);
    start..end
}

fn hide(text: &str, spans: &[Range<usize>]) -> String {
    let mut out = String::with_capacity(text.len());
    let mut done = 0;
    for span in spans {
        if span.start >= done {
            out.push_str(&text[done..span.start]);
            out.push_str(MASK);
        }
        done = done.max(span.end);
    }
    out.push_str(&text[done..]);
    out
}

fn hide_seen(kept: &mut String, depth: usize) -> Option<u32> {
    let table = table();
    let every = table.tokens.iter().chain(&table.bearer);
    let mut seen = Seen::at(kept, depth);
    if seen.layers.len() < depth {
        return None;
    }
    let mut count = 0;
    for re in every.chain(&table.assigned) {
        let found: Vec<Range<usize>> = re
            .captures_iter(&seen.text)
            .filter_map(|caps| secret_span(&caps))
            .map(|span| seen.original(kept, span))
            .collect();
        if !found.is_empty() {
            count += found.len() as u32;
            *kept = hide(kept, &found);
            seen = Seen::at(kept, depth);
        }
    }
    Some(count)
}

pub fn mask_text(text: &str) -> Option<(String, u32)> {
    let mut kept = text.to_string();
    let mut count = 0;
    for depth in 0..=VIEWS {
        let Some(found) = hide_seen(&mut kept, depth) else {
            return Some((kept, count));
        };
        count += found;
    }
    let deeper = Seen::at(&kept, VIEWS + 1).layers.len() > VIEWS;
    (!deeper).then_some((kept, count))
}

pub fn mask(text: &str) -> (String, u32) {
    mask_text(text).unwrap_or_else(|| (MASK.to_string(), 1))
}

fn names_a_secret(key: &str) -> bool {
    let probe = format!("\"{key}\":\"{MASK}\"");
    let assigned = table().assigned.as_ref();
    assigned.is_some_and(|re| re.is_match(&probe))
}

fn counted(text: &str, count: &mut u32) -> String {
    let (text, found) = mask(text);
    *count += found;
    text
}

struct Fields<'a>(Vec<(String, &'a RawValue)>);

impl<'de> Deserialize<'de> for Fields<'de> {
    fn deserialize<D: Deserializer<'de>>(from: D) -> Result<Fields<'de>, D::Error> {
        struct Every;

        impl<'de> Visitor<'de> for Every {
            type Value = Fields<'de>;

            fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str("an object")
            }

            fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Fields<'de>, A::Error> {
                let mut fields = Vec::new();
                while let Some(field) = map.next_entry()? {
                    fields.push(field);
                }
                Ok(Fields(fields))
            }
        }

        from.deserialize_map(Every)
    }
}

fn mask_field(key: &str, raw: &str, depth: usize, count: &mut u32) -> Option<String> {
    let hidden = names_a_secret(key)
        && serde_json::from_str::<String>(raw)
            .is_ok_and(|text| text.len() >= 4 && !masked_already(&text));
    let value = if hidden {
        *count += 1;
        serde_json::to_string(MASK).ok()?
    } else {
        mask_raw(raw, depth, count)?
    };
    let key = serde_json::to_string(&counted(key, count)).ok()?;
    Some(format!("{key}:{value}"))
}

fn mask_raw(raw: &str, depth: usize, count: &mut u32) -> Option<String> {
    let deeper = depth.checked_sub(1)?;
    match raw.as_bytes().first()? {
        b'"' => {
            let held: String = serde_json::from_str(raw).ok()?;
            let (masked, found) = mask_text(&held)?;
            *count += found;
            if found == 0 {
                return Some(raw.to_string());
            }
            serde_json::to_string(&masked).ok()
        }
        b'[' => {
            let items: Vec<&RawValue> = serde_json::from_str(raw).ok()?;
            let masked: Option<Vec<String>> = items
                .into_iter()
                .map(|item| mask_raw(item.get(), deeper, count))
                .collect();
            Some(format!("[{}]", masked?.join(",")))
        }
        b'{' => {
            let Fields(fields) = serde_json::from_str(raw).ok()?;
            let masked: Option<Vec<String>> = fields
                .into_iter()
                .map(|(key, value)| mask_field(&key, value.get(), deeper, count))
                .collect();
            Some(format!("{{{}}}", masked?.join(",")))
        }
        _ => Some(raw.to_string()),
    }
}

pub fn mask_json(text: &str) -> Option<(String, u32)> {
    let mut count = 0;
    let whole = serde_json::from_str::<&RawValue>(text).ok();
    match whole.and_then(|raw| mask_raw(raw.get(), JSON_DEPTH, &mut count)) {
        Some(_) if count == 0 => Some((text.to_string(), 0)),
        Some(masked) => Some((masked, count)),
        None => mask_text(text).filter(|(masked, _)| {
            whole.is_none() || serde_json::from_str::<&RawValue>(masked).is_ok()
        }),
    }
}

fn spots(text: &str) -> impl Iterator<Item = (usize, &str)> {
    let table = table();
    let whole = table.tokens.iter().chain(&table.bearer);
    let assigned = table.assigned.iter();
    whole
        .flat_map(move |re| re.find_iter(text))
        .map(|found| (found.start(), found.as_str()))
        .chain(
            assigned
                .flat_map(move |re| re.captures_iter(text))
                .filter_map(|caps| caps.name("value"))
                .map(|found| (found.start(), found.as_str()))
                .filter(|(_, value)| value.starts_with(['"', '\'']) && !masked_already(value))
                .map(|(at, value)| (at, value.trim_matches(['"', '\'']))),
        )
}

pub fn secrets(text: &str) -> impl Iterator<Item = &str> {
    spots(text).map(|(_, value)| value)
}

pub fn first_secret(text: &str) -> Option<usize> {
    spots(text).map(|(at, _)| at).min()
}

pub fn known_token(text: &str) -> bool {
    table().tokens.iter().any(|re| re.is_match(text))
}

pub fn has_secret(text: &str) -> bool {
    secrets(text).next().is_some()
}

pub fn cut_middle(text: &str, cap: usize) -> (String, bool) {
    if text.len() <= cap {
        return (text.to_string(), false);
    }
    let budget = cap.saturating_sub(CUT_MARK.len());
    let mut head = budget / 2;
    while head > 0 && !text.is_char_boundary(head) {
        head -= 1;
    }
    let mut tail = text.len().saturating_sub(budget - budget / 2);
    while tail < text.len() && !text.is_char_boundary(tail) {
        tail += 1;
    }
    let mut out = String::with_capacity(cap);
    out.push_str(&text[..head]);
    out.push_str(CUT_MARK);
    out.push_str(&text[tail..]);
    (out, true)
}

pub fn shape_ok(kind: &str, text: &str) -> bool {
    if !JSON_KINDS.contains(&kind) {
        return true;
    }
    serde_json::from_str::<Value>(text).is_ok_and(|v| v.is_object())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_span_that_splits_an_escape_takes_its_whole_line() {
        let text = "one two\nthree";
        let split = Seen {
            text: String::new(),
            layers: vec![vec![Unit {
                view: 1..3,
                from: 1..6,
            }]],
        };
        assert_eq!(split.original(text, 2..4), 0..7);
        assert_eq!(split.original(text, 0..2), 0..7);
        assert_eq!(split.original(text, 1..3), 1..6);
        let line = split.original(text, 2..4);
        assert_eq!(hide(text, &[line.clone(), line]), format!("{MASK}\nthree"));
    }
}
