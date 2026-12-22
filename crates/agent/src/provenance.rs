use crate::auto_hard_ask::forms;
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

pub(crate) const WINDOW: usize = 12;
const MAX_MARKS: usize = 1_000_000;
const MAX_PATH_CHECKS: usize = 256;
const PATH_MAX: usize = 1024;
const SHELL_ACTS: &str = "$`;|&<>*?\\\"";
const BARE_ACTS: &str = "(){}[]!'";

#[derive(Default)]
pub(crate) struct Provenance {
    marks: HashSet<u64>,
    full: bool,
    told: bool,
    written: HashSet<String>,
}

fn dropped(b: u8) -> bool {
    b.is_ascii_whitespace() || matches!(b, b'\'' | b'"' | b'`')
}

fn squeeze(text: &str) -> (Vec<u8>, Vec<usize>) {
    let mut out = Vec::with_capacity(text.len());
    let mut starts = Vec::new();
    let mut gap = true;
    for b in text.bytes() {
        if dropped(b) {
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

fn path_spans(text: &str) -> Vec<(usize, usize, bool)> {
    let mut spans = Vec::new();
    let mut at = 0;
    for line in text.split_inclusive(['\n', '\r']) {
        for quote in ['"', '\''] {
            let marks: Vec<usize> = line.match_indices(quote).map(|(i, _)| i).collect();
            spans.extend(marks.windows(2).map(|w| (at + w[0] + 1, at + w[1], true)));
        }
        let mut start = 0;
        for (i, c) in line.char_indices() {
            if c.is_whitespace() || "\"';|&<>()".contains(c) {
                spans.push((at + start, at + i, false));
                start = i + c.len_utf8();
            }
        }
        spans.push((at + start, at + line.len(), false));
        at += line.len();
    }
    spans.retain(|(from, to, _)| from < to && to - from <= PATH_MAX);
    spans
}

fn plain_path(text: &str, quoted: bool) -> bool {
    !text.starts_with(['~', '#'])
        && !text
            .chars()
            .any(|c| c.is_control() || SHELL_ACTS.contains(c) || !quoted && BARE_ACTS.contains(c))
}

fn named(parts: &[&str], hit: &[bool], folder: &Path, temp: Option<&Path>) -> Vec<bool> {
    let mut named = vec![false; hit.len()];
    let roots: Vec<PathBuf> = std::iter::once(folder)
        .chain(temp)
        .filter_map(|root| root.canonicalize().ok())
        .collect();
    let inside = |name: &str| {
        folder
            .join(name)
            .canonicalize()
            .is_ok_and(|real| roots.iter().any(|root| real.starts_with(root)))
    };
    let mut checked: HashMap<&str, bool> = HashMap::new();
    let mut base = 0;
    for part in parts {
        for (from, to, quoted) in path_spans(part) {
            let name = &part[from..to];
            let span = base + from..base + to;
            if !hit[span.clone()].contains(&true) || !plain_path(name, quoted) {
                continue;
            }
            let room = checked.len() < MAX_PATH_CHECKS;
            let exists = match checked.get(name) {
                Some(known) => *known,
                None if room => {
                    let known = inside(name);
                    checked.insert(name, known);
                    known
                }
                None => false,
            };
            if exists {
                named[span].fill(true);
            }
        }
        base += part.len();
    }
    named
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

    #[cfg(test)]
    pub fn quotes(&self, input: &Value) -> bool {
        self.quotes_beyond_paths(input, None, None)
    }

    pub fn saturated(&self) -> bool {
        self.full
    }

    pub fn quotes_beyond_paths(
        &self,
        input: &Value,
        folder: Option<&Path>,
        temp: Option<&Path>,
    ) -> bool {
        if self.full {
            return true;
        }
        if self.marks.is_empty() {
            return false;
        }
        let mut found = Vec::new();
        strings(input, &mut found);
        let text = found.concat();
        let (bytes, _) = squeeze(&text);
        if bytes.len() < WINDOW {
            return false;
        }
        let hits: Vec<usize> = bytes
            .windows(WINDOW)
            .enumerate()
            .filter(|(_, window)| self.marks.contains(&hash(window)))
            .map(|(at, _)| at)
            .collect();
        let Some(folder) = folder.filter(|_| !hits.is_empty()) else {
            return !hits.is_empty();
        };
        let origins: Vec<usize> = text
            .bytes()
            .enumerate()
            .filter(|(_, b)| !dropped(*b))
            .map(|(i, _)| i)
            .collect();
        let mut hit = vec![false; text.len()];
        for &at in &hits {
            for &origin in &origins[at..at + WINDOW] {
                hit[origin] = true;
            }
        }
        let named = named(&found, &hit, folder, temp);
        hits.iter()
            .any(|&at| origins[at..at + WINDOW].iter().any(|&i| !named[i]))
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
            || self
                .written
                .iter()
                .any(|written| crate::shell_writes::covers(written, file))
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
