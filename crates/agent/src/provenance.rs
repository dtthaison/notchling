use crate::auto_hard_ask::forms;
use serde_json::Value;
use std::collections::HashSet;
use std::path::Path;

pub(crate) const WINDOW: usize = 12;
const MAX_MARKS: usize = 1_000_000;

#[derive(Default)]
pub(crate) struct Provenance {
    marks: HashSet<u64>,
    full: bool,
    told: bool,
    written: HashSet<String>,
}

fn squeeze(text: &str) -> (Vec<u8>, Vec<usize>) {
    let mut out = Vec::with_capacity(text.len());
    let mut starts = Vec::new();
    let mut gap = true;
    for b in text.bytes() {
        if b.is_ascii_whitespace() || matches!(b, b'\'' | b'"' | b'`') {
            gap = true;
            continue;
        }
        if gap {
            starts.push(out.len());
        }
        gap = false;
        out.push(b.to_ascii_lowercase());
    }
    (out, starts)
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
        let (bytes, starts) = squeeze(text);
        for start in starts {
            if start + WINDOW > bytes.len() {
                break;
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
        let (bytes, _) = squeeze(&found.concat());
        bytes.len() >= WINDOW
            && bytes
                .windows(WINDOW)
                .any(|window| self.marks.contains(&hash(window)))
    }

    pub fn saturated_news(&mut self) -> bool {
        if self.full && !self.told {
            self.told = true;
            return true;
        }
        false
    }

    pub fn wrote(&mut self, path: &Path) {
        let text = path.to_string_lossy();
        self.written.extend(forms(None, &text));
    }

    pub fn wrote_by(&mut self, command: &str, folder: Option<&Path>) {
        self.written
            .extend(crate::shell_writes::writes_of(command, folder));
    }

    fn is_written(&self, file: &str) -> bool {
        self.written.contains(file)
            || self.written.iter().any(|written| {
                file.strip_prefix(written.trim_end_matches('/'))
                    .is_some_and(|rest| rest.starts_with('/'))
            })
    }

    pub fn runs_written(&self, command: &str, folder: Option<&Path>) -> bool {
        !self.written.is_empty()
            && crate::auto_shell::runs_files(command, folder)
                .iter()
                .any(|file| self.is_written(file))
    }
}

#[cfg(test)]
#[path = "provenance_tests.rs"]
mod tests;
