use super::zone::{protected, ZoneSet};
use notchling_engine::cluster::text::unseen;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::collections::BTreeSet;

pub const VERSION: u64 = 1;
pub const MAX_TOTAL: usize = 32 * 1024;
pub const MAX_GOAL: usize = 400;
pub const MAX_LINE: usize = 200;
pub const MAX_PATH: usize = 300;
pub const MAX_WHERE: usize = 20;
pub const MAX_DONE: usize = 8;
pub const MAX_OUT: usize = 8;
pub const MIN_SPLIT: usize = 2;
pub const MAX_SPLIT: usize = 6;
pub const MAX_PART_TITLE: usize = 120;
pub const MAX_PROTECTED_SHOWN: usize = 50;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Bug,
    Feature,
    Refactor,
    Docs,
}

impl Kind {
    pub fn as_str(self) -> &'static str {
        match self {
            Kind::Bug => "bug",
            Kind::Feature => "feature",
            Kind::Refactor => "refactor",
            Kind::Docs => "docs",
        }
    }

    pub fn parse(text: &str) -> Option<Kind> {
        match text {
            "bug" => Some(Kind::Bug),
            "feature" => Some(Kind::Feature),
            "refactor" => Some(Kind::Refactor),
            "docs" => Some(Kind::Docs),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Size {
    S,
    M,
    L,
}

impl Size {
    pub fn as_str(self) -> &'static str {
        match self {
            Size::S => "S",
            Size::M => "M",
            Size::L => "L",
        }
    }

    pub fn parse(text: &str) -> Option<Size> {
        match text {
            "S" => Some(Size::S),
            "M" => Some(Size::M),
            "L" => Some(Size::L),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SpecError {
    TooBig,
    Shape,
    Version,
    Goal,
    Kind,
    Where,
    Adds,
    DoneWhen,
    AgentPath,
    OutOfScope,
    Size,
    Split,
}

impl SpecError {
    pub fn code(self) -> &'static str {
        match self {
            SpecError::TooBig => "too_big",
            SpecError::Shape => "shape",
            SpecError::Version => "version",
            SpecError::Goal => "goal",
            SpecError::Kind => "kind",
            SpecError::Where => "where",
            SpecError::Adds => "adds",
            SpecError::DoneWhen => "done_when",
            SpecError::AgentPath => "agent_path",
            SpecError::OutOfScope => "out_of_scope",
            SpecError::Size => "size",
            SpecError::Split => "split",
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct Tracked {
    files: BTreeSet<String>,
}

impl Tracked {
    pub fn from_files<'a>(files: impl IntoIterator<Item = &'a str>) -> Tracked {
        Tracked {
            files: files.into_iter().map(str::to_string).collect(),
        }
    }

    pub fn has(&self, path: &str) -> bool {
        self.files.contains(path) || !self.files_under(path).is_empty()
    }

    pub fn files_under(&self, path: &str) -> Vec<String> {
        if self.files.contains(path) {
            return vec![path.to_string()];
        }
        let prefix = format!("{path}/");
        self.files
            .range(prefix.clone()..)
            .take_while(|f| f.starts_with(&prefix))
            .cloned()
            .collect()
    }

    pub fn len(&self) -> usize {
        self.files.len()
    }

    pub fn is_empty(&self) -> bool {
        self.files.is_empty()
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Part {
    pub title: String,
    pub why: String,
    pub where_: Vec<String>,
    pub size: Size,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Spec {
    pub goal: String,
    pub kind: Kind,
    pub where_: Vec<String>,
    pub adds: Vec<String>,
    pub done_when: Vec<String>,
    pub agent_path: String,
    pub out_of_scope: Vec<String>,
    pub size: Size,
    pub split: Vec<Part>,
}

fn line(value: Option<&Value>, max: usize, required: bool) -> Option<String> {
    let text = match value {
        None | Some(Value::Null) if !required => return Some(String::new()),
        Some(Value::String(s)) => s.trim(),
        _ => return None,
    };
    if text.chars().any(char::is_control) {
        return None;
    }
    let shown: String = text.chars().filter(|c| !unseen(*c)).collect();
    let shown = shown.trim();
    let ok = shown.chars().count() <= max && (!required || !shown.is_empty());
    ok.then(|| shown.to_string())
}

fn lines(value: Option<&Value>, min: usize, max: usize) -> Option<Vec<String>> {
    let items = match value {
        None | Some(Value::Null) if min == 0 => return Some(Vec::new()),
        Some(Value::Array(a)) => a,
        _ => return None,
    };
    if items.len() < min || items.len() > max {
        return None;
    }
    items
        .iter()
        .map(|v| line(Some(v), MAX_LINE, true))
        .collect()
}

pub fn clean_path(text: &str) -> Option<String> {
    let path = text.trim().strip_suffix('/').unwrap_or_else(|| text.trim());
    let ok = (1..=MAX_PATH).contains(&path.chars().count())
        && !path.starts_with('/')
        && !path.contains('\\')
        && !path.chars().any(unseen)
        && path
            .split('/')
            .all(|c| !c.is_empty() && c != "." && c != "..");
    ok.then(|| path.to_string())
}

fn paths(value: Option<&Value>, min: usize, tracked: &Tracked, exist: bool) -> Option<Vec<String>> {
    let items = match value {
        None | Some(Value::Null) if min == 0 => return Some(Vec::new()),
        Some(Value::Array(a)) => a,
        _ => return None,
    };
    if items.len() < min || items.len() > MAX_WHERE {
        return None;
    }
    let mut out: Vec<String> = Vec::new();
    for item in items {
        let path = clean_path(item.as_str()?)?;
        if tracked.has(&path) != exist {
            return None;
        }
        if !out.contains(&path) {
            out.push(path);
        }
    }
    Some(out)
}

fn part(value: &Value, tracked: &Tracked) -> Option<Part> {
    let size = Size::parse(value.get("size")?.as_str()?).filter(|s| *s != Size::L)?;
    Some(Part {
        title: line(value.get("title"), MAX_PART_TITLE, true)?,
        why: line(value.get("why"), MAX_LINE, false)?,
        where_: paths(value.get("where"), 1, tracked, true)?,
        size,
    })
}

impl Spec {
    pub fn parse(value: &Value, tracked: &Tracked) -> Result<Spec, SpecError> {
        if value.to_string().len() > MAX_TOTAL {
            return Err(SpecError::TooBig);
        }
        if !value.is_object() {
            return Err(SpecError::Shape);
        }
        if value.get("v").and_then(Value::as_u64) != Some(VERSION) {
            return Err(SpecError::Version);
        }
        let goal = line(value.get("goal"), MAX_GOAL, true).ok_or(SpecError::Goal)?;
        let kind = value
            .get("kind")
            .and_then(Value::as_str)
            .and_then(Kind::parse)
            .ok_or(SpecError::Kind)?;
        let where_ = paths(value.get("where"), 1, tracked, true).ok_or(SpecError::Where)?;
        let adds = paths(value.get("adds"), 0, tracked, false).ok_or(SpecError::Adds)?;
        let done_when = lines(value.get("doneWhen"), 1, MAX_DONE).ok_or(SpecError::DoneWhen)?;
        let agent_path =
            line(value.get("agentPath"), MAX_LINE, false).ok_or(SpecError::AgentPath)?;
        let out_of_scope =
            lines(value.get("outOfScope"), 0, MAX_OUT).ok_or(SpecError::OutOfScope)?;
        let size = value
            .get("size")
            .and_then(Value::as_str)
            .and_then(Size::parse)
            .ok_or(SpecError::Size)?;
        let split = match value.get("split") {
            None | Some(Value::Null) => Vec::new(),
            Some(Value::Array(parts)) => parts
                .iter()
                .map(|p| part(p, tracked))
                .collect::<Option<Vec<Part>>>()
                .ok_or(SpecError::Split)?,
            Some(_) => return Err(SpecError::Split),
        };
        let split_ok =
            split.is_empty() || (size == Size::L && (MIN_SPLIT..=MAX_SPLIT).contains(&split.len()));
        if !split_ok {
            return Err(SpecError::Split);
        }
        Ok(Spec {
            goal,
            kind,
            where_,
            adds,
            done_when,
            agent_path,
            out_of_scope,
            size,
            split,
        })
    }

    pub fn to_json(&self) -> Value {
        let split: Vec<Value> = self
            .split
            .iter()
            .map(|p| {
                json!({"title": p.title, "why": p.why, "where": p.where_, "size": p.size.as_str()})
            })
            .collect();
        json!({
            "v": VERSION, "goal": self.goal, "kind": self.kind.as_str(), "where": self.where_,
            "adds": self.adds, "doneWhen": self.done_when, "agentPath": self.agent_path,
            "outOfScope": self.out_of_scope, "size": self.size.as_str(), "split": split,
        })
    }

    pub fn hash(&self) -> String {
        Sha256::digest(self.to_json().to_string().as_bytes())
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect()
    }

    pub fn has_parts(&self) -> bool {
        !self.split.is_empty()
    }

    pub fn all_paths(&self) -> Vec<&str> {
        let mut out: Vec<&str> = self.where_.iter().map(String::as_str).collect();
        for part in &self.split {
            for p in &part.where_ {
                if !out.contains(&p.as_str()) {
                    out.push(p);
                }
            }
        }
        out
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Plan {
    pub spec: Spec,
    pub protected: Vec<String>,
    pub outside: bool,
    pub issue_number: u64,
    pub issue_sha256: String,
    pub output: Option<String>,
}

pub struct PlanInput<'a> {
    pub zones: Option<&'a ZoneSet>,
    pub tracked: &'a Tracked,
    pub issue_number: u64,
    pub issue_sha256: &'a str,
    pub author: &'a str,
    pub maintainer: &'a str,
}

impl Plan {
    pub fn build(spec: Spec, input: &PlanInput<'_>) -> Plan {
        let mut existing: Vec<String> = Vec::new();
        for path in spec.all_paths() {
            for file in input.tracked.files_under(path) {
                if !existing.contains(&file) {
                    existing.push(file);
                }
            }
        }
        let existing: Vec<&str> = existing.iter().map(String::as_str).collect();
        let adds: Vec<&str> = spec.adds.iter().map(String::as_str).collect();
        let protected = protected(input.zones, &existing, &adds);
        Plan {
            spec,
            protected,
            outside: !input.author.eq_ignore_ascii_case(input.maintainer),
            issue_number: input.issue_number,
            issue_sha256: input.issue_sha256.to_string(),
            output: None,
        }
    }

    pub fn to_json(&self) -> Value {
        let mut out = self.spec.to_json();
        out["protected"] = json!(self.protected);
        out["outside"] = json!(self.outside);
        out["issue"] = json!({"number": self.issue_number, "sha256": self.issue_sha256});
        if let Some(output) = &self.output {
            out["output"] = json!(output);
        }
        out
    }

    pub fn is_protected(&self) -> bool {
        !self.protected.is_empty()
    }

    pub fn markdown(&self) -> String {
        let spec = &self.spec;
        let mut out = format!(
            "# Plan for issue #{}\n\nKind: {}. Size: {}.\n",
            self.issue_number,
            spec.kind.as_str(),
            spec.size.as_str()
        );
        if self.outside {
            out.push_str("\nThe issue was not written by the maintainer.\n");
        }
        if self.is_protected() {
            out.push_str("\nTouches paths outside the safe zone.\n");
        }
        out.push_str(&format!("\n## Goal\n\n{}\n", spec.goal));
        section(&mut out, "Where", &spec.where_, "- ");
        section(&mut out, "Adds", &spec.adds, "- ");
        section(
            &mut out,
            "Outside the safe zone",
            &self.shown_protected(),
            "- ",
        );
        section(&mut out, "Done when", &spec.done_when, "- [ ] ");
        if !spec.agent_path.is_empty() {
            out.push_str(&format!("\n## Agent path\n\n{}\n", spec.agent_path));
        }
        section(&mut out, "Out of scope", &spec.out_of_scope, "- ");
        if spec.has_parts() {
            out.push_str("\n## Split\n\n");
            for (n, p) in spec.split.iter().enumerate() {
                out.push_str(&format!("{}. {} ({})", n + 1, p.title, p.size.as_str()));
                if !p.why.is_empty() {
                    out.push_str(&format!(": {}", p.why));
                }
                out.push('\n');
                for w in &p.where_ {
                    out.push_str(&format!("   - {w}\n"));
                }
            }
        }
        out
    }

    pub fn shown_protected(&self) -> Vec<String> {
        self.protected
            .iter()
            .take(MAX_PROTECTED_SHOWN)
            .cloned()
            .collect()
    }
}

fn section(out: &mut String, title: &str, items: &[String], bullet: &str) {
    if items.is_empty() {
        return;
    }
    out.push_str(&format!("\n## {title}\n\n"));
    for item in items {
        out.push_str(&format!("{bullet}{item}\n"));
    }
}
