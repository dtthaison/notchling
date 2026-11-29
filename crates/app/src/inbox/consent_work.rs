use notchling_locale as t;
use serde_json::Value;

use super::consent_card::Untrusted;
use crate::bots::reviews::plain;
use crate::bots::room::lines as text_lines;

pub const KINDS: [&str; 7] = [
    "plan",
    "work_approve",
    "work_reject",
    "work_retry",
    "work_priority",
    "work_steer",
    "output_change",
];
pub const PATHS_SHOWN: usize = 6;
pub const PATH_CHARS: usize = 120;
pub const GOAL_CHARS: usize = 400;
pub const LINE_CHARS: usize = 200;
pub const LIST_LINES: usize = 8;
pub const PARTS_SHOWN: usize = 6;
pub const NOTE_CHARS: usize = 2_000;
const KIND_WORDS: [&str; 5] = ["bug", "feature", "refactor", "docs", "chore"];
const SIZES: [&str; 3] = ["S", "M", "L"];

pub fn is_work(kind: &str) -> bool {
    KINDS.contains(&kind)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Labels {
    pub allow: Option<&'static str>,
    pub deny: Option<&'static str>,
    pub change: Option<&'static str>,
}

pub const PLAIN_LABELS: Labels = Labels {
    allow: None,
    deny: None,
    change: None,
};

pub fn labels(view: &Value) -> Labels {
    if view.get("kind").and_then(Value::as_str) == Some("plan") {
        Labels {
            allow: Some(t::consent::work_approve_plan()),
            deny: Some(t::consent::work_reject_plan()),
            change: Some(t::consent::work_edit_plan()),
        }
    } else {
        PLAIN_LABELS
    }
}

fn change(view: &Value) -> &Value {
    view.get("change").unwrap_or(&Value::Null)
}

fn word(value: &Value, key: &str, max: usize) -> Option<String> {
    let text = plain(value.get(key)?.as_str()?, max);
    (!text.is_empty()).then_some(text)
}

fn strings(value: &Value, key: &str, each: usize) -> Vec<String> {
    value
        .get(key)
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .map(|s| plain(s, each))
        .filter(|s| !s.is_empty())
        .collect()
}

pub fn path_list(paths: &[String]) -> String {
    let mut out = paths
        .iter()
        .take(PATHS_SHOWN)
        .cloned()
        .collect::<Vec<_>>()
        .join(", ");
    if paths.len() > PATHS_SHOWN {
        out = [
            out,
            t::consent::work_plan_more(&(paths.len() - PATHS_SHOWN).to_string()),
        ]
        .join(" ");
    }
    out
}

fn plan_lines(change: &Value) -> Vec<String> {
    let mut out = Vec::new();
    match change.get("protected") {
        Some(Value::Array(_)) => {
            let paths = strings(change, "protected", PATH_CHARS);
            if !paths.is_empty() {
                out.push(t::consent::work_plan_protected(
                    paths.len() as u64,
                    &path_list(&paths),
                ));
            }
        }
        Some(Value::Bool(true)) => out.push(t::consent::work_plan_protected_unknown().to_owned()),
        _ => {}
    }
    let places = strings(change, "where", PATH_CHARS);
    if !places.is_empty() {
        out.push(t::consent::work_plan_changes(
            places.len() as u64,
            &path_list(&places),
        ));
    }
    let adds = strings(change, "adds", PATH_CHARS);
    if !adds.is_empty() {
        out.push(t::consent::work_plan_adds(
            adds.len() as u64,
            &path_list(&adds),
        ));
    }
    let size = word(change, "size", 1).filter(|s| SIZES.contains(&s.as_str()));
    let kind = word(change, "kind", 8).filter(|k| KIND_WORDS.contains(&k.as_str()));
    if let (Some(size), Some(kind)) = (size, kind) {
        out.push(t::consent::work_plan_size(&size, &kind));
    }
    if let Some(number) = change
        .get("issue")
        .and_then(|i| i.get("number"))
        .and_then(Value::as_u64)
    {
        out.push(t::consent::work_plan_issue(&number.to_string()));
    }
    let parts = change
        .get("split")
        .and_then(Value::as_array)
        .map_or(0, Vec::len);
    if parts >= 2 {
        out.push(t::consent::work_plan_split(&parts.to_string()));
    }
    if change.get("outside").and_then(Value::as_bool) == Some(true) {
        out.push(t::consent::work_plan_outside().to_owned());
    }
    out
}

fn applied<'a>(change: &'a Value, key: &str) -> Option<&'a Value> {
    change.get("apply")?.get("args")?.get(key)
}

pub fn lines(view: &Value) -> Vec<String> {
    let kind = view.get("kind").and_then(Value::as_str).unwrap_or_default();
    let change = change(view);
    if kind == "plan" {
        return plan_lines(change);
    }
    let Some(project) = word(change, "project", 48) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    match kind {
        "work_approve" => out.push(t::consent::work_approve(&project)),
        "work_reject" => out.push(t::consent::work_reject(&project)),
        "work_retry" => out.push(t::consent::work_retry(&project)),
        "work_priority" => {
            if let Some(to) = applied(change, "priority")
                .and_then(Value::as_str)
                .map(|p| plain(p, 12))
                .filter(|p| !p.is_empty())
            {
                match word(change, "from", 12) {
                    Some(from) => out.push(t::consent::work_priority_from_to(&project, &from, &to)),
                    None => out.push(t::consent::work_priority_to(&project, &to)),
                }
            }
        }
        "work_steer" => {
            let target = applied(change, "for")
                .and_then(Value::as_str)
                .map(|f| plain(f, 24))
                .filter(|f| !f.is_empty())
                .unwrap_or_else(|| "next".to_owned());
            out.push(t::consent::work_steer(&target, &project));
        }
        "output_change" => {
            if let Some(name) = word(change, "name", 40) {
                out.push(t::consent::work_output_name(&name));
            }
            let kilobytes = change
                .get("size")
                .and_then(Value::as_u64)
                .map(|b| b.div_ceil(1024).max(1).to_string());
            if let (Some(kind), Some(kilobytes)) = (word(change, "kind", 12), kilobytes) {
                out.push(t::consent::work_output_detail(&kind, &kilobytes));
            }
        }
        _ => {}
    }
    out
}

fn bullets(items: &[String]) -> Vec<String> {
    items.iter().map(|i| ["-", i.as_str()].join(" ")).collect()
}

fn plan_words(change: &Value) -> Option<String> {
    let mut blocks: Vec<String> = Vec::new();
    let mut block = |heading: &str, body: Vec<String>| {
        if !body.is_empty() {
            blocks.push([vec![heading.to_owned()], body].concat().join("\n"));
        }
    };
    block(
        t::consent::work_plan_goal(),
        word(change, "goal", GOAL_CHARS).into_iter().collect(),
    );
    block(
        t::consent::work_plan_done_when(),
        bullets(&strings(change, "doneWhen", LINE_CHARS)),
    );
    block(
        t::consent::work_plan_agent_path(),
        word(change, "agentPath", LINE_CHARS).into_iter().collect(),
    );
    let out_of_scope: Vec<String> = strings(change, "outOfScope", LINE_CHARS)
        .into_iter()
        .take(LIST_LINES)
        .collect();
    block(t::consent::work_plan_out_of_scope(), bullets(&out_of_scope));
    let parts: Vec<String> = change
        .get("split")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|part| word(part, "title", LINE_CHARS))
        .take(PARTS_SHOWN)
        .collect();
    block(t::consent::work_plan_parts(), bullets(&parts));
    (!blocks.is_empty()).then(|| blocks.join("\n\n"))
}

pub fn words(view: &Value) -> Option<Untrusted> {
    let kind = view.get("kind").and_then(Value::as_str)?;
    let change = change(view);
    let (label, body) = match kind {
        "plan" => (t::consent::card_untrusted_label(), plan_words(change)?),
        "work_approve" | "work_reject" | "work_retry" | "work_priority" => (
            t::consent::work_title_label(),
            word(change, "title", LINE_CHARS)?,
        ),
        "work_steer" => (
            t::consent::work_note_label(),
            text_lines(change.get("text")?.as_str()?, NOTE_CHARS),
        ),
        _ => return None,
    };
    (!body.is_empty()).then(|| Untrusted {
        label: label.to_owned(),
        note: Some(t::consent::card_untrusted_note().to_owned()),
        text: body,
    })
}

#[cfg(test)]
#[path = "consent_work_tests.rs"]
mod tests;
