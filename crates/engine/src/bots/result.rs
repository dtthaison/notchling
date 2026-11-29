use serde_json::Value;

use super::model::{Task, TaskStatus, WorkItem};
use super::propose::{Proposal, Proposed};
use super::store::{BotStore, StoreError};

pub const DATA_BYTES: usize = 64 * 1024;
pub const SPEC_BYTES: usize = 32 * 1024;
pub const TITLE_CHARS: usize = 80;
pub const WHY_CHARS: usize = 400;
pub const NOTE_CHARS: usize = 400;
pub const TASK_CHARS: usize = 120;
pub const MAX_TASKS: usize = 20;
pub const MAX_PATHS: usize = 20;
pub const MAX_PROPOSALS: usize = 3;
pub const MAX_NOTES: usize = 5;
pub const AGENT_NOTES_PER_ITEM: u32 = 50;
const PATH_CHARS: usize = 200;
const KINDS: [&str; 4] = ["bug", "feature", "docs", "chore"];

#[derive(Clone, Debug, PartialEq)]
pub struct ProposalIn {
    pub kind: String,
    pub title: String,
    pub why: Option<String>,
    pub paths: Vec<String>,
    pub subject: Option<(String, String)>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Parsed {
    pub spec: Option<Value>,
    pub tasks: Vec<(String, Option<TaskStatus>)>,
    pub proposals: Vec<ProposalIn>,
    pub notes: Vec<String>,
}

pub struct Context<'a> {
    pub item: &'a WorkItem,
    pub run: Option<&'a str>,
    pub bot: Option<&'a str>,
    pub by: &'a str,
    pub now: i64,
}

#[derive(Debug, Default, PartialEq)]
pub struct Applied {
    pub tasks: usize,
    pub notes: usize,
    pub proposals: Vec<Proposed>,
}

fn text(value: &Value, cap: usize) -> Option<String> {
    let text = value.as_str()?.trim();
    (!text.is_empty() && text.chars().count() <= cap).then(|| text.to_string())
}

fn plain(text: &str, cap: usize) -> bool {
    !text.is_empty()
        && text.chars().count() <= cap
        && text.chars().all(|c| c.is_ascii_graphic() && c != '\\')
}

pub fn path_ok(path: &str) -> bool {
    plain(path, PATH_CHARS)
        && !path.starts_with('/')
        && !path.split('/').any(|part| part == ".." || part.is_empty())
}

pub fn clean_proposal(value: &Value) -> Result<ProposalIn, &'static str> {
    let kind = value
        .get("kind")
        .and_then(Value::as_str)
        .filter(|k| KINDS.contains(k))
        .ok_or("kind")?;
    let title = value
        .get("title")
        .and_then(|t| text(t, TITLE_CHARS))
        .ok_or("title")?;
    let why = match value.get("why").filter(|w| !w.is_null()) {
        Some(w) => Some(text(w, WHY_CHARS).ok_or("why")?),
        None => None,
    };
    let mut paths = Vec::new();
    if let Some(list) = value.get("where").filter(|w| !w.is_null()) {
        let list = list.as_array().ok_or("where")?;
        if list.len() > MAX_PATHS {
            return Err("where");
        }
        for path in list {
            let path = path.as_str().filter(|p| path_ok(p)).ok_or("where")?;
            paths.push(path.to_string());
        }
    }
    let subject = match value.get("subject").filter(|s| !s.is_null()) {
        Some(s) => {
            let kind = s.get("type").and_then(Value::as_str).ok_or("subject")?;
            let reference = s.get("ref").and_then(Value::as_str).ok_or("subject")?;
            let kind_ok = !kind.is_empty()
                && kind.len() <= 16
                && kind.chars().all(|c| c.is_ascii_lowercase());
            if !kind_ok || !plain(reference, 100) || kind == "t" {
                return Err("subject");
            }
            Some((kind.to_string(), reference.to_string()))
        }
        None => None,
    };
    Ok(ProposalIn {
        kind: kind.to_string(),
        title,
        why,
        paths,
        subject,
    })
}

pub fn parse(data: &Value) -> Result<Parsed, &'static str> {
    let object = data.as_object().ok_or("data")?;
    if data.to_string().len() > DATA_BYTES {
        return Err("too_big");
    }
    let mut out = Parsed::default();
    if let Some(spec) = object.get("spec").filter(|s| !s.is_null()) {
        if !spec.is_object() || spec.to_string().len() > SPEC_BYTES {
            return Err("spec");
        }
        out.spec = Some(spec.clone());
    }
    if let Some(tasks) = object.get("tasks").filter(|t| !t.is_null()) {
        let tasks = tasks.as_array().ok_or("tasks")?;
        if tasks.len() > MAX_TASKS {
            return Err("tasks");
        }
        for task in tasks {
            let title = task
                .get("title")
                .and_then(|t| text(t, TASK_CHARS))
                .ok_or("tasks")?;
            let status = match task.get("status").filter(|s| !s.is_null()) {
                Some(s) => Some(
                    s.as_str()
                        .and_then(TaskStatus::parse)
                        .ok_or("tasks")?,
                ),
                None => None,
            };
            out.tasks.push((title, status));
        }
    }
    if let Some(list) = object.get("proposals").filter(|p| !p.is_null()) {
        let list = list.as_array().ok_or("proposals")?;
        if list.len() > MAX_PROPOSALS {
            return Err("proposals");
        }
        for one in list {
            out.proposals.push(clean_proposal(one).map_err(|_| "proposals")?);
        }
    }
    if let Some(list) = object.get("notes").filter(|n| !n.is_null()) {
        let list = list.as_array().ok_or("notes")?;
        if list.len() > MAX_NOTES {
            return Err("notes");
        }
        for note in list {
            out.notes.push(text(note, NOTE_CHARS).ok_or("notes")?);
        }
    }
    Ok(out)
}

impl BotStore {
    pub fn apply_result(&self, ctx: &Context<'_>, parsed: &Parsed) -> Result<Applied, StoreError> {
        let mut applied = Applied::default();
        if !parsed.tasks.is_empty() {
            let have = self.list_tasks(&ctx.item.id)?;
            let mut next = have
                .iter()
                .filter_map(|t| t.id.parse::<u32>().ok())
                .max()
                .unwrap_or(0);
            let mut total = have.len();
            for (title, status) in &parsed.tasks {
                if total >= MAX_TASKS {
                    break;
                }
                next += 1;
                total += 1;
                self.add_task(&Task {
                    item: ctx.item.id.clone(),
                    id: next.to_string(),
                    title: title.clone(),
                    status: status.unwrap_or(TaskStatus::Todo),
                    order: next,
                })?;
                applied.tasks += 1;
            }
        }
        let mut used = self.agent_note_count(&ctx.item.id)?;
        for note in &parsed.notes {
            if used >= AGENT_NOTES_PER_ITEM {
                break;
            }
            self.add_note(&ctx.item.id, "note", ctx.by, note, ctx.now)?;
            used += 1;
            applied.notes += 1;
        }
        for one in &parsed.proposals {
            let links: Vec<(String, String)> = Vec::new();
            let subject = one
                .subject
                .as_ref()
                .map(|(kind, reference)| (kind.as_str(), reference.as_str()));
            let proposal = Proposal {
                project: &ctx.item.project,
                organization: &ctx.item.organization,
                kind: &one.kind,
                title: &one.title,
                why: one.why.as_deref(),
                paths: &one.paths,
                links: &links,
                subject,
                parent: None,
                by: ctx.by,
                origin: "agent",
                run: ctx.run,
                bot: ctx.bot,
                session: None,
                unverified: false,
                now: ctx.now,
            };
            applied.proposals.push(self.propose(&proposal)?);
        }
        Ok(applied)
    }
}

#[cfg(test)]
#[path = "result_tests.rs"]
mod tests;
