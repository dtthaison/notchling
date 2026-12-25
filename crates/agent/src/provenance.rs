use crate::auto_hard_ask::forms;
use regex::Regex;
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

pub(crate) const WINDOW: usize = 12;
const MAX_MARKS: usize = 1_000_000;
const MAX_PATH_CHECKS: usize = 256;
const PATH_MAX: usize = 1024;
const SHELL_ACTS: &str = "$`;|&<>*?\\\"";
const BARE_ACTS: &str = "(){}[]!'";
const MAX_URLS: usize = 50_000;
const URL: &str = r#"https?://[^\s"'<>`\\)\]}]+"#;
const WEB_TOOL: &str = "WebFetch";

#[derive(Default)]
pub(crate) struct Provenance {
    marks: HashSet<u64>,
    web: HashSet<u64>,
    by_server: HashMap<String, HashSet<u64>>,
    urls: HashSet<u64>,
    full: bool,
    told: bool,
    written: HashSet<String>,
    ran: HashSet<String>,
    tried: HashSet<String>,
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

fn server_of(tool: &str) -> Option<&str> {
    tool.strip_prefix("mcp__")?
        .split_once("__")
        .map(|(server, _)| server)
}

fn address(url: &str) -> &str {
    let url = url.split_once('#').map_or(url, |(url, _)| url);
    url.trim_end_matches(['.', ',', ';', ':', '!', '?', '/'])
}

fn addresses(text: &str) -> Vec<u64> {
    static URLS: OnceLock<Option<Regex>> = OnceLock::new();
    URLS.get_or_init(|| Regex::new(URL).ok())
        .as_ref()
        .map(|re| {
            re.find_iter(text)
                .map(|found| hash(address(found.as_str()).as_bytes()))
                .collect()
        })
        .unwrap_or_default()
}

impl Provenance {
    #[cfg(test)]
    pub fn observe(&mut self, text: &str) {
        self.observe_from("", text);
    }

    pub fn observe_from(&mut self, tool: &str, text: &str) {
        if self.full {
            return;
        }
        if self.urls.len() < MAX_URLS {
            self.urls.extend(addresses(text));
        }
        let (bytes, starts) = squeeze(text);
        let kept: usize = self.by_server.values().map(HashSet::len).sum();
        let mut room = MAX_MARKS.saturating_sub(kept + self.marks.len() + self.web.len());
        let marks = match server_of(tool) {
            Some(server) => self.by_server.entry(server.to_string()).or_default(),
            None if tool == WEB_TOOL => &mut self.web,
            None => &mut self.marks,
        };
        for start in starts {
            if start + WINDOW > bytes.len() {
                break;
            }
            if room == 0 {
                self.full = true;
                self.marks.clear();
                self.web.clear();
                self.by_server.clear();
                return;
            }
            if marks.insert(hash(&bytes[start..start + WINDOW])) {
                room -= 1;
            }
        }
    }

    fn marked(&self, asking: Option<&str>, web: bool, mark: u64) -> bool {
        self.marks.contains(&mark)
            || web && self.web.contains(&mark)
            || self
                .by_server
                .iter()
                .any(|(server, marks)| asking != Some(server) && marks.contains(&mark))
    }

    pub fn returned_url(&self, input: &Value) -> bool {
        let mut found = Vec::new();
        strings(input, &mut found);
        let mut urls = found.iter().filter(|text| text.contains("://")).peekable();
        !self.full
            && urls.peek().is_some()
            && urls.all(|url| self.urls.contains(&hash(address(url.trim()).as_bytes())))
    }

    pub fn quotes_from_elsewhere(
        &self,
        tool: &str,
        input: &Value,
        folder: Option<&Path>,
        temp: Option<&Path>,
    ) -> bool {
        self.quotes_any(server_of(tool), true, input, folder, temp)
    }

    pub fn quotes_beyond_web(
        &self,
        input: &Value,
        folder: Option<&Path>,
        temp: Option<&Path>,
    ) -> bool {
        self.quotes_any(None, false, input, folder, temp)
    }

    #[cfg(test)]
    pub fn quotes(&self, input: &Value) -> bool {
        self.quotes_beyond_paths(input, None, None)
    }

    pub fn quotes_beyond_paths(
        &self,
        input: &Value,
        folder: Option<&Path>,
        temp: Option<&Path>,
    ) -> bool {
        self.quotes_any(None, true, input, folder, temp)
    }

    fn quotes_any(
        &self,
        asking: Option<&str>,
        web: bool,
        input: &Value,
        folder: Option<&Path>,
        temp: Option<&Path>,
    ) -> bool {
        if self.full {
            return true;
        }
        if self.marks.is_empty() && self.web.is_empty() && self.by_server.is_empty() {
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
            .filter(|(_, window)| self.marked(asking, web, hash(window)))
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

    pub fn ran(&mut self, command: &str) {
        self.ran.insert(command.to_string());
    }

    pub fn ran_before(&self, command: &str) -> bool {
        !self.full && self.ran.contains(command)
    }

    pub fn tried(&mut self, command: &str) {
        self.tried.insert(command.to_string());
    }

    pub fn was_tried(&self, command: &str) -> bool {
        self.tried.contains(command)
    }

    pub fn wrote(&mut self, path: &Path) {
        let text = path.to_string_lossy();
        self.written.extend(forms(None, &text));
    }

    pub fn wrote_by(&mut self, command: &str, folder: Option<&Path>) {
        self.written
            .extend(crate::shell_writes::writes_of(command, folder));
    }

    pub fn is_written(&self, file: &str) -> bool {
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
