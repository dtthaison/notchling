use serde_json::Value;
use std::collections::HashSet;

pub(crate) const WINDOW: usize = 32;
const MAX_MARKS: usize = 1_000_000;

#[derive(Default)]
pub(crate) struct Provenance {
    marks: HashSet<u64>,
    full: bool,
}

fn squeeze(text: &str) -> Vec<u8> {
    let mut out = Vec::with_capacity(text.len());
    let mut space = false;
    for b in text.bytes() {
        if b.is_ascii_whitespace() {
            space = true;
            continue;
        }
        if space && !out.is_empty() {
            out.push(b' ');
        }
        space = false;
        out.push(b);
    }
    out
}

fn hash(bytes: &[u8]) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in bytes {
        h ^= u64::from(*b);
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    h
}

fn strings<'a>(value: &'a Value, out: &mut Vec<&'a str>) {
    match value {
        Value::String(s) => out.push(s),
        Value::Array(items) => items.iter().for_each(|v| strings(v, out)),
        Value::Object(map) => map.values().for_each(|v| strings(v, out)),
        _ => {}
    }
}

impl Provenance {
    pub fn observe(&mut self, text: &str) {
        if self.full {
            return;
        }
        let bytes = squeeze(text);
        if bytes.len() < WINDOW {
            return;
        }
        for start in 0..=bytes.len() - WINDOW {
            if start > 0 && bytes[start - 1] != b' ' {
                continue;
            }
            if self.marks.len() >= MAX_MARKS {
                self.full = true;
                self.marks.clear();
                return;
            }
            self.marks.insert(hash(&bytes[start..start + WINDOW]));
        }
    }

    pub fn quotes(&self, input: &Value) -> bool {
        if self.full {
            return true;
        }
        if self.marks.is_empty() {
            return false;
        }
        let mut found = Vec::new();
        strings(input, &mut found);
        found.into_iter().any(|text| self.quotes_text(text))
    }

    fn quotes_text(&self, text: &str) -> bool {
        let bytes = squeeze(text);
        bytes.len() >= WINDOW
            && bytes
                .windows(WINDOW)
                .any(|window| self.marks.contains(&hash(window)))
    }
}

#[cfg(test)]
#[path = "provenance_tests.rs"]
mod tests;
