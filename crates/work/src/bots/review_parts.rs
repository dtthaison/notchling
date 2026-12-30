use super::diff_scan::named_lockfile;
use super::review::{
    report, too_large_report, Finding, Findings, ReportInput, Severity, Verdict, MAX_CHANGED_LINES,
    MAX_FINDINGS,
};
use crate::github::MAX_DIFF;
use serde_json::{json, Value};

pub const MAX_PARTS: usize = 8;
pub const MAX_HUNK_LINES: usize = 2000;
const MAX_OTHERS: usize = 300;
const ASSET_ENDS: [&str; 16] = [
    "png", "jpg", "jpeg", "gif", "webp", "ico", "icns", "pdf", "woff", "woff2", "ttf", "otf",
    "mp3", "wav", "mp4", "mov",
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LeftReason {
    Lockfile,
    Generated,
    Binary,
    Asset,
    Rename,
    TooLarge,
    NoRoom,
    Cut,
    NoAnswer,
}

impl LeftReason {
    pub fn code(self) -> &'static str {
        match self {
            LeftReason::Lockfile => "lock_file",
            LeftReason::Generated => "generated",
            LeftReason::Binary | LeftReason::Asset => "binary",
            LeftReason::Rename => "rename",
            LeftReason::TooLarge => "too_large",
            LeftReason::NoRoom => "no_room",
            LeftReason::Cut => "cut",
            LeftReason::NoAnswer => "no_answer",
        }
    }

    fn unread(self) -> bool {
        matches!(
            self,
            LeftReason::Generated
                | LeftReason::Binary
                | LeftReason::TooLarge
                | LeftReason::NoRoom
                | LeftReason::Cut
                | LeftReason::NoAnswer
        )
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LeftOut {
    pub file: String,
    pub reason: LeftReason,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Part {
    pub files: Vec<String>,
    pub diff: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Split {
    pub parts: Vec<Part>,
    pub left_out: Vec<LeftOut>,
}

impl Split {
    pub fn others(&self, at: usize) -> Vec<String> {
        let own = self.parts.get(at).map(|p| p.files.as_slice());
        let mut others: Vec<String> = Vec::new();
        for file in self.parts.iter().flat_map(|p| &p.files) {
            if others.len() == MAX_OTHERS {
                break;
            }
            if !own.unwrap_or_default().contains(file) && !others.contains(file) {
                others.push(file.clone());
            }
        }
        others
    }

    pub fn unread(&self) -> bool {
        self.left_out.iter().any(|l| l.reason.unread())
    }

    pub fn leave(&mut self, file: &str, reason: LeftReason) {
        match self.left_out.iter_mut().find(|l| l.file == file) {
            Some(kept) if reason.unread() && !kept.reason.unread() => kept.reason = reason,
            Some(_) => {}
            None => self.left_out.push(LeftOut {
                file: file.to_string(),
                reason,
            }),
        }
    }
}

struct Changed<'a> {
    path: String,
    previous: Option<String>,
    head: &'a str,
    hunks: Vec<&'a str>,
    binary: bool,
    moved: bool,
}

fn pieces<'a>(text: &'a str, marker: &str) -> (&'a str, Vec<&'a str>) {
    let mut at = 0;
    let starts: Vec<usize> = text
        .split_inclusive('\n')
        .filter_map(|line| {
            let start = at;
            at += line.len();
            line.starts_with(marker).then_some(start)
        })
        .collect();
    let lead = &text[..starts.first().copied().unwrap_or(text.len())];
    let ends = starts.iter().skip(1).copied().chain([text.len()]);
    let found = starts
        .iter()
        .zip(ends)
        .map(|(start, end)| &text[*start..end])
        .collect();
    (lead, found)
}

fn unquoted(path: &str) -> &str {
    let path = path.trim_end_matches(['\r', '\t']);
    path.strip_prefix('"')
        .and_then(|p| p.strip_suffix('"'))
        .unwrap_or(path)
}

fn side(line: &str, marker: &str, prefix: &str) -> Option<String> {
    let path = unquoted(line.strip_prefix(marker)?);
    (path != "/dev/null").then(|| path.strip_prefix(prefix).unwrap_or(path).to_string())
}

fn twice(rest: &str) -> Option<&str> {
    let half = rest.len() / 2;
    if rest.as_bytes().get(half) != Some(&b' ') {
        return None;
    }
    let old = unquoted(rest.get(..half)?).strip_prefix("a/")?;
    let new = unquoted(rest.get(half + 1..)?).strip_prefix("b/")?;
    (old == new).then_some(new)
}

fn named(line: &str) -> Option<String> {
    let rest = line.strip_prefix("diff --git ")?;
    if let Some(path) = twice(rest.trim_end_matches(['\r', '\t'])) {
        return Some(path.to_string());
    }
    let (_, path) = rest
        .rsplit_once(" b/")
        .or_else(|| rest.rsplit_once(" \"b/"))?;
    Some(path.trim_end_matches(['"', '\r', '\t']).to_string())
}

fn changed(block: &str) -> Changed<'_> {
    let (head, hunks) = pieces(block, "@@");
    let (mut old, mut new, mut from, mut to) = (None, None, None, None);
    let mut binary = false;
    let mut mode = false;
    for line in head.lines() {
        old = old.or_else(|| side(line, "--- ", "a/"));
        new = new.or_else(|| side(line, "+++ ", "b/"));
        from = from
            .or_else(|| side(line, "rename from ", ""))
            .or_else(|| side(line, "copy from ", ""));
        to = to
            .or_else(|| side(line, "rename to ", ""))
            .or_else(|| side(line, "copy to ", ""));
        binary |= line.starts_with("Binary files ") || line == "GIT binary patch";
        mode |= line.starts_with("old mode ");
    }
    let moved = from.is_some() && !mode;
    let path = new
        .or(to)
        .or_else(|| old.clone())
        .or_else(|| head.lines().next().and_then(named))
        .unwrap_or_default();
    let previous = from.or(old).filter(|p| *p != path);
    Changed {
        path,
        previous,
        head,
        hunks,
        binary,
        moved,
    }
}

fn asset(path: &str) -> bool {
    let name = path.rsplit('/').next().unwrap_or(path);
    name.rsplit_once('.')
        .is_some_and(|(_, end)| ASSET_ENDS.contains(&end.to_ascii_lowercase().as_str()))
}

impl Changed<'_> {
    fn every_end(&self, holds: impl Fn(&str) -> bool) -> bool {
        std::iter::once(self.path.as_str())
            .chain(self.previous.as_deref())
            .all(holds)
    }

    fn left(&self) -> Option<LeftReason> {
        if self.every_end(named_lockfile) {
            Some(LeftReason::Lockfile)
        } else if self.binary && self.every_end(asset) {
            Some(LeftReason::Asset)
        } else if self.binary {
            Some(LeftReason::Binary)
        } else if self.moved && self.hunks.is_empty() {
            Some(LeftReason::Rename)
        } else {
            None
        }
    }
}

const TEST_FOLDERS: [&str; 6] = ["tests", "test", "__tests__", "testdata", "fixtures", "spec"];
const TEST_ENDS: [&str; 13] = [
    "_test.rs",
    "_tests.rs",
    "/tests.rs",
    "_test.go",
    "_test.py",
    "_test.dart",
    ".test.ts",
    ".test.tsx",
    ".test.js",
    ".spec.ts",
    ".spec.js",
    "Tests.swift",
    "Test.java",
];
const TEXT_FOLDERS: [&str; 3] = ["docs", "locales", "changes"];
const TEXT_ENDS: [&str; 9] = [
    ".md", ".mdx", ".rst", ".adoc", ".txt", ".ftl", ".po", ".arb", ".strings",
];

fn choice(path: &str) -> u8 {
    let mut folders: Vec<&str> = path.split('/').collect();
    let name = folders.pop().unwrap_or_default();
    let rooted = format!("/{name}");
    let test = folders.iter().any(|f| TEST_FOLDERS.contains(f))
        || TEST_ENDS.iter().any(|end| rooted.ends_with(end))
        || (name.starts_with("test_") && name.ends_with(".py"));
    if test {
        return 1;
    }
    let built = name == "CMakeLists.txt" || name.starts_with("requirements");
    let text = folders.first().is_some_and(|f| TEXT_FOLDERS.contains(f))
        || (!built && TEXT_ENDS.iter().any(|end| name.ends_with(end)));
    if text {
        2
    } else {
        0
    }
}

fn folder(path: &str) -> &str {
    path.rsplit_once('/').map_or("", |(folder, _)| folder)
}

fn hunk_lines(hunk: &str) -> usize {
    hunk.lines()
        .skip(1)
        .filter(|l| l.starts_with('+') || l.starts_with('-'))
        .count()
}

struct Chunk<'a> {
    hunks: Vec<&'a str>,
    lines: usize,
    bytes: usize,
    alone: bool,
}

fn written_bytes(text: &str) -> usize {
    text.len() + usize::from(!text.is_empty() && !text.ends_with('\n'))
}

fn chunks<'a>(file: &Changed<'a>) -> (Vec<Chunk<'a>>, bool) {
    let total: usize = file.hunks.iter().map(|h| hunk_lines(h)).sum();
    let head = written_bytes(file.head);
    let held: usize = head + file.hunks.iter().map(|h| written_bytes(h)).sum::<usize>();
    let whole = |hunks, lines, bytes, alone| Chunk {
        hunks,
        lines,
        bytes,
        alone,
    };
    if total <= MAX_CHANGED_LINES && held <= MAX_DIFF {
        return (vec![whole(file.hunks.clone(), total, held, false)], false);
    }
    let mut out = Vec::new();
    let mut open: Vec<&str> = Vec::new();
    let mut size = 0;
    let mut bytes = head;
    let mut too_large = file.hunks.is_empty();
    for hunk in &file.hunks {
        let lines = hunk_lines(hunk);
        let long = written_bytes(hunk);
        if lines > MAX_HUNK_LINES || head + long > MAX_DIFF {
            too_large = true;
            continue;
        }
        let full = size + lines > MAX_CHANGED_LINES || bytes + long > MAX_DIFF;
        if full && !open.is_empty() {
            out.push(whole(std::mem::take(&mut open), size, bytes, false));
            size = 0;
            bytes = head;
        }
        if lines > MAX_CHANGED_LINES {
            out.push(whole(vec![hunk], lines, head + long, true));
        } else {
            open.push(hunk);
            size += lines;
            bytes += long;
        }
    }
    if !open.is_empty() {
        out.push(whole(open, size, bytes, false));
    }
    (out, too_large)
}

#[derive(Default)]
struct Filling<'a> {
    lines: usize,
    bytes: usize,
    alone: bool,
    files: Vec<(usize, Vec<&'a str>)>,
}

fn push_lines(out: &mut String, text: &str) {
    out.push_str(text);
    if !text.is_empty() && !text.ends_with('\n') {
        out.push('\n');
    }
}

fn written(filling: &Filling<'_>, files: &[Changed<'_>]) -> Part {
    let mut part = Part {
        files: Vec::new(),
        diff: String::new(),
    };
    for (at, hunks) in &filling.files {
        part.files.push(files[*at].path.clone());
        push_lines(&mut part.diff, files[*at].head);
        for hunk in hunks {
            push_lines(&mut part.diff, hunk);
        }
    }
    part
}

pub fn split(diff: &str, cut: bool, generated: &dyn Fn(&str) -> bool) -> Split {
    let mut blocks = pieces(diff, "diff --git ").1;
    let broken = if cut { blocks.pop() } else { None };
    let files: Vec<Changed<'_>> = blocks.into_iter().map(changed).collect();
    let mut out = Split::default();
    let listed: Vec<bool> = files.iter().map(|f| f.every_end(generated)).collect();
    let mut order = Vec::new();
    for (at, file) in files.iter().enumerate() {
        match file.left() {
            Some(reason) => out.leave(&file.path, reason),
            None => order.push(at),
        }
    }
    order.sort_by_key(|at| (listed[*at], choice(&files[*at].path)));
    let mut filling: Vec<Filling<'_>> = Vec::new();
    for at in order {
        let file = &files[at];
        let (long, full) = if listed[at] {
            (LeftReason::Generated, LeftReason::Generated)
        } else {
            (LeftReason::TooLarge, LeftReason::NoRoom)
        };
        let (chunks, too_large) = chunks(file);
        if too_large {
            out.leave(&file.path, long);
        }
        for chunk in chunks {
            let fits = |p: &Filling<'_>| {
                !chunk.alone
                    && !p.alone
                    && p.lines + chunk.lines <= MAX_CHANGED_LINES
                    && p.bytes + chunk.bytes <= MAX_DIFF
            };
            let beside = |p: &Filling<'_>| {
                p.files
                    .iter()
                    .any(|(other, _)| folder(&files[*other].path) == folder(&file.path))
            };
            let found = filling
                .iter()
                .position(|p| fits(p) && beside(p))
                .or_else(|| filling.iter().position(fits));
            let slot = match found {
                Some(slot) => slot,
                None if filling.len() < MAX_PARTS => {
                    filling.push(Filling {
                        alone: chunk.alone,
                        ..Filling::default()
                    });
                    filling.len() - 1
                }
                None => {
                    out.leave(&file.path, full);
                    continue;
                }
            };
            let part = &mut filling[slot];
            part.lines += chunk.lines;
            part.bytes += chunk.bytes;
            match part.files.iter_mut().find(|(other, _)| *other == at) {
                Some((_, hunks)) => hunks.extend(chunk.hunks),
                None => part.files.push((at, chunk.hunks)),
            }
        }
    }
    out.parts = filling.iter().map(|f| written(f, &files)).collect();
    if let Some(block) = broken {
        out.leave(&changed(block).path, LeftReason::Cut);
    }
    out
}

fn weight(severity: Severity) -> u8 {
    match severity {
        Severity::High => 0,
        Severity::Medium => 1,
        Severity::Low => 2,
    }
}

fn badness(verdict: Verdict) -> u8 {
    match verdict {
        Verdict::Merge => 0,
        Verdict::Changes => 1,
        Verdict::NotRight => 2,
    }
}

fn own_file(part: &Part, named: &str) -> Option<String> {
    [
        Some(named),
        named.strip_prefix("b/"),
        named.strip_prefix("a/"),
        named.strip_prefix("./"),
    ]
    .into_iter()
    .flatten()
    .find(|name| part.files.iter().any(|file| file == name))
    .map(str::to_string)
}

pub fn join(parts: &[(&Part, &Findings)]) -> Findings {
    let mut verdict = Verdict::Merge;
    let mut findings: Vec<Finding> = Vec::new();
    for (part, found) in parts {
        if badness(found.verdict) > badness(verdict) {
            verdict = found.verdict;
        }
        let elsewhere = |named: &str| parts.iter().find_map(|(other, _)| own_file(other, named));
        let unplaced = found.verdict != Verdict::Merge
            && found
                .findings
                .iter()
                .all(|f| own_file(part, &f.file).is_none() && elsewhere(&f.file).is_some());
        for finding in &found.findings {
            let file = match (own_file(part, &finding.file), elsewhere(&finding.file)) {
                (Some(file), _) => file,
                (None, Some(_)) if !unplaced => continue,
                (None, Some(file)) => file,
                (None, None) => finding.file.clone(),
            };
            let finding = Finding {
                file,
                ..finding.clone()
            };
            if !findings.contains(&finding) {
                findings.push(finding);
            }
        }
    }
    findings.sort_by_key(|f| weight(f.severity));
    findings.truncate(MAX_FINDINGS);
    Findings { verdict, findings }
}

fn with_parts(bytes: Vec<u8>, parts: usize, left: &[LeftOut]) -> Vec<u8> {
    let Ok(mut value) = serde_json::from_slice::<Value>(&bytes) else {
        return bytes;
    };
    let Some(map) = value.as_object_mut() else {
        return bytes;
    };
    let unread = left.iter().any(|l| l.reason.unread());
    let left: Vec<Value> = left
        .iter()
        .map(|l| json!({"file": l.file, "reason": l.reason.code()}))
        .collect();
    map.insert("parts".to_string(), json!(parts));
    map.insert("leftOut".to_string(), Value::Array(left));
    if unread {
        map.insert("unread".to_string(), Value::Bool(true));
    }
    serde_json::to_vec(&value).unwrap_or(bytes)
}

pub fn report_in_parts(
    input: &ReportInput<'_>,
    found: &Findings,
    parts: usize,
    left: &[LeftOut],
) -> Vec<u8> {
    with_parts(report(input, found), parts, left)
}

pub fn too_large_in_parts(input: &ReportInput<'_>, left: &[LeftOut]) -> Vec<u8> {
    let bytes = too_large_report(input);
    if left.is_empty() {
        return bytes;
    }
    with_parts(bytes, 0, left)
}

pub fn left_files(report: &Value) -> Vec<String> {
    report
        .get("leftOut")
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or_default()
        .iter()
        .filter_map(|l| l.get("file").and_then(Value::as_str))
        .map(str::to_string)
        .collect()
}

pub fn left_unread(report: &Value) -> bool {
    report.get("unread").and_then(Value::as_bool) == Some(true)
}
