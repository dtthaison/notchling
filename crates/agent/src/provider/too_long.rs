use regex::Regex;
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
];
const LIMITS: &[&str] = &[
    r#"n_ctx"?\s*[:=]\s*(\d+)"#,
    r"(\d[\d,]*) maximum context length",
    r"context (?:length|size|window|limit)(?: is| of)?\D{0,12}(\d[\d,]*)",
    r"> (\d[\d,]*) maximum",
    r"tokens allowed \((\d[\d,]*)\)",
    r"input length should be \[\d+, (\d+)\]",
];

pub(crate) fn too_long(code: u16, body: &str) -> Option<Option<u64>> {
    static PATTERNS: OnceLock<Vec<Regex>> = OnceLock::new();
    let body = body.to_lowercase();
    if !matches!(code, 400 | 413 | 422 | 500) || !SIGNS.iter().any(|sign| body.contains(sign)) {
        return None;
    }
    let patterns = PATTERNS.get_or_init(|| LIMITS.iter().flat_map(|re| Regex::new(re)).collect());
    let limit = patterns.iter().find_map(|re| {
        let digits = re.captures(&body)?.get(1)?.as_str().replace(',', "");
        digits.parse::<u64>().ok()
    });
    Some(limit)
}

#[cfg(test)]
#[path = "too_long_tests.rs"]
mod tests;
