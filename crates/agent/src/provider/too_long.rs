use regex::Regex;
use serde_json::Value;
use std::sync::OnceLock;

const SIGNS: &[&str] = &[
    "maximum context length",
    "context_length_exceeded",
    "context length exceeded",
    "exceeds the available context",
    "exceed_context_size",
    "exceeds the context window",
    "exceed the context window",
    "exceed context limit",
    "exceeds the model's context",
    "exceeds the maximum number of tokens",
    "greater than the context length",
    "context length of only",
    "prompt is too long",
    "input is too long",
    "range of input length",
    "`inputs` must have less than",
    "tokens + `max_new_tokens` must be <=",
];
const LIMITS: &[&str] = &[
    r"n_ctx\s*[:=]\s*(\d+)",
    r"\d \+ \d+ > (\d[\d,]*)",
    r"(\d[\d,]*) maximum context length",
    r"context (?:length|size|window|limit)(?: is| of)?\D{0,12}(\d[\d,]*)",
    r"> (\d[\d,]*) maximum",
    r"tokens allowed \((\d[\d,]*)\)",
    r"input length should be \[\d+, (\d+)\]",
    r"must have less than (\d[\d,]*) tokens",
    r"`max_new_tokens` must be <= (\d[\d,]*)",
];
const SENT_BACK: &[&str] = &["input", "inputs", "prompt", "messages", "request", "body"];
const REPEATS: &[&str] = &["'input':", "\"input\":"];
const WORDS_MAX: usize = 4000;

fn before_a_repeat(text: &str) -> &str {
    let from = REPEATS.iter().filter_map(|mark| text.find(mark)).min();
    &text[..from.unwrap_or(text.len())]
}

fn gather(value: &Value, name: &str, out: &mut String) {
    match value {
        Value::Object(fields) => fields
            .iter()
            .filter(|(name, _)| !SENT_BACK.contains(&name.as_str()))
            .for_each(|(name, field)| gather(field, name, out)),
        Value::Array(items) => items.iter().for_each(|item| gather(item, name, out)),
        Value::String(text) => out.push_str(&format!("{name}: {}\n", before_a_repeat(text))),
        Value::Number(number) => out.push_str(&format!("{name}: {number}\n")),
        _ => {}
    }
}

fn own_words(body: &str) -> String {
    let mut out = String::new();
    match serde_json::from_str::<Value>(body) {
        Ok(Value::String(text)) => out = before_a_repeat(&text).to_string(),
        Ok(value) => gather(&value, "", &mut out),
        Err(_) => out = before_a_repeat(body).to_string(),
    }
    out.truncate(out.floor_char_boundary(WORDS_MAX));
    out.to_lowercase()
}

pub(crate) fn too_long(code: u16, body: &str) -> Option<Option<u64>> {
    static PATTERNS: OnceLock<Vec<Regex>> = OnceLock::new();
    if !matches!(code, 400 | 413 | 422 | 500) {
        return None;
    }
    let said = own_words(body);
    if !SIGNS.iter().any(|sign| said.contains(sign)) {
        return None;
    }
    let patterns = PATTERNS.get_or_init(|| LIMITS.iter().flat_map(|re| Regex::new(re)).collect());
    let limit = patterns.iter().find_map(|re| {
        let digits = re.captures(&said)?.get(1)?.as_str().replace(',', "");
        digits.parse::<u64>().ok()
    });
    Some(limit)
}

#[cfg(test)]
#[path = "too_long_tests.rs"]
mod tests;
