use notchling_locale as t;
use serde_json::Value;

use crate::bots::reviews::plain;

const NAME_CHARS: usize = 60;
const ITEMS: usize = 8;

pub fn is_build(change: &Value) -> bool {
    matches!(
        change.get("action").and_then(Value::as_str),
        Some("grant" | "mark" | "shortcut" | "replay")
    )
}

fn field<'a>(change: &'a Value, key: &str) -> Option<&'a Value> {
    change
        .get(key)
        .or_else(|| change.pointer("/apply/args")?.get(key))
}

fn word(change: &Value, key: &str) -> Option<String> {
    let value = plain(field(change, key)?.as_str()?, NAME_CHARS);
    (!value.is_empty()).then_some(value)
}

fn names(change: &Value, key: &str) -> Vec<String> {
    field(change, key)
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .map(|n| plain(n, NAME_CHARS))
        .filter(|n| !n.is_empty())
        .collect()
}

fn list(values: &[String]) -> String {
    let shown = values
        .iter()
        .take(ITEMS)
        .cloned()
        .collect::<Vec<_>>()
        .join(", ");
    match values.len().saturating_sub(ITEMS) {
        0 => shown,
        more => t::consent::grant_more(&shown, &more.to_string()),
    }
}

fn publish_word(action: &str) -> String {
    match action {
        "push" => t::consent::grant_publish_push(),
        "draft_pr" => t::consent::grant_publish_draft_pr(),
        "ready" => t::consent::grant_publish_ready(),
        "issue" => t::consent::grant_publish_issue(),
        "child" => t::consent::grant_publish_child(),
        "label" => t::consent::grant_publish_label(),
        "unlabel" => t::consent::grant_publish_unlabel(),
        "comment" => t::consent::grant_publish_comment(),
        other => return other.to_owned(),
    }
    .to_owned()
}

fn pick(power: Option<&Value>, words: fn(&str, &str, &str) -> String) -> Option<String> {
    let power = power.filter(|p| p.is_object())?;
    Some(words(
        &word(power, "model")?,
        &word(power, "tool")?,
        &word(power, "effort")?,
    ))
}

fn ends(change: &Value, now_ms: i64) -> Option<String> {
    let at = field(change, "expiresAt").and_then(Value::as_i64)?;
    (at > 0).then(|| {
        let secs = at as f64 / 1000.0;
        let offset = notchling_engine::pages::clock::local_offset_secs(secs);
        t::consent::grant_ends(&crate::chat::message_meta::date_text(
            now_ms as f64 / 1000.0,
            secs,
            offset,
        ))
    })
}

fn or_none(values: &[String], some: fn(&str) -> String, none: fn() -> &'static str) -> String {
    if values.is_empty() {
        none().to_owned()
    } else {
        some(&list(values))
    }
}

fn grant_lines(change: &Value, now_ms: i64) -> Vec<String> {
    let mut out = Vec::new();
    if let Some(project) = word(change, "project") {
        out.push(t::consent::bots_project(&project));
    }
    if let Some(bot) = word(change, "bot") {
        out.push(t::consent::grant_bot(&bot));
    }
    out.push(or_none(
        &names(change, "tools"),
        t::consent::grant_tools,
        t::consent::grant_no_tools,
    ));
    out.push(or_none(
        &names(change, "paths"),
        t::consent::grant_paths,
        t::consent::grant_no_paths,
    ));
    out.push(or_none(
        &names(change, "commands"),
        t::consent::grant_commands,
        t::consent::grant_no_commands,
    ));
    out.push(
        if field(change, "network").and_then(Value::as_bool) == Some(true) {
            t::consent::grant_network().to_owned()
        } else {
            t::consent::grant_no_network().to_owned()
        },
    );
    let powers = field(change, "powers").filter(|p| p.is_object());
    let publish: Vec<String> = powers
        .map(|p| names(p, "publish"))
        .unwrap_or_default()
        .iter()
        .map(|a| publish_word(a))
        .collect();
    out.push(or_none(
        &publish,
        t::consent::grant_publish,
        t::consent::grant_no_publish,
    ));
    out.push(
        if powers
            .and_then(|p| p.get("checks"))
            .and_then(Value::as_bool)
            == Some(true)
        {
            t::consent::grant_checks().to_owned()
        } else {
            t::consent::grant_no_checks().to_owned()
        },
    );
    out.extend(pick(
        powers.and_then(|p| p.get("writer")),
        t::consent::grant_writer,
    ));
    out.extend(pick(
        powers.and_then(|p| p.get("stepUp")),
        t::consent::grant_step_up,
    ));
    out.extend(ends(change, now_ms));
    out
}

fn mark_lines(change: &Value) -> Vec<String> {
    let (Some(node), Some(kind)) = (word(change, "node"), word(change, "kind")) else {
        return Vec::new();
    };
    let on = field(change, "on").and_then(Value::as_bool) != Some(false);
    let line = match (on, kind.as_str()) {
        (true, "checks") => t::consent::grant_mark_on_checks(&node),
        (true, "model") => t::consent::grant_mark_on_model(&node),
        (true, "publish") => t::consent::grant_mark_on_publish(&node),
        (false, "checks") => t::consent::grant_mark_off_checks(&node),
        (false, "model") => t::consent::grant_mark_off_model(&node),
        (false, "publish") => t::consent::grant_mark_off_publish(&node),
        _ => return Vec::new(),
    };
    let mut out = vec![line];
    if let Some(count) = field(change, "atOnce")
        .and_then(Value::as_u64)
        .filter(|_| on)
    {
        out.push(t::consent::grant_mark_at_once(count.min(999)));
    }
    out
}

fn shortcut_lines(change: &Value) -> Vec<String> {
    let Some(project) = word(change, "project") else {
        return Vec::new();
    };
    let on = field(change, "on").and_then(Value::as_bool) == Some(true);
    vec![
        t::consent::bots_project(&project),
        if on {
            t::consent::grant_shortcut_on(&project)
        } else {
            t::consent::grant_shortcut_off(&project)
        },
    ]
}

fn replay_lines(change: &Value) -> Vec<String> {
    let Some(set) = word(change, "set") else {
        return Vec::new();
    };
    let mut out = vec![t::consent::grant_replay(&set)];
    let items = field(change, "items")
        .and_then(Value::as_array)
        .map_or(0, Vec::len);
    if items > 0 {
        out.push(t::consent::grant_replay_items(items as u64));
    }
    out
}

pub fn lines(change: &Value, now_ms: i64) -> Vec<String> {
    match change.get("action").and_then(Value::as_str) {
        Some("grant") => grant_lines(change, now_ms),
        Some("mark") => mark_lines(change),
        Some("shortcut") => shortcut_lines(change),
        Some("replay") => replay_lines(change),
        _ => Vec::new(),
    }
}

#[cfg(test)]
#[path = "consent_build_tests.rs"]
mod tests;
