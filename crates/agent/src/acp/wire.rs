use super::out::Out;
use super::session::Start;
use crate::model_options::Effort;
use crate::permission::Mode;
use crate::run::{Event, Outcome, Stop};
use crate::transcript::{Block, Line, Record};
use serde_json::{json, Value};
use std::path::PathBuf;

pub(super) const COMPACTION: &str = "compact";

pub(super) fn initialize() -> Value {
    json!({
        "protocolVersion": 1,
        "agentCapabilities": {
            "loadSession": true,
            "promptCapabilities": {"image": false, "audio": false, "embeddedContext": false},
            "_meta": {"notchling": {"queue": true, "steer": true, "takeBack": true, "ask": true, "compact": true}},
        },
        "agentInfo": {
            "name": "notchling-agent",
            "title": "Notchling Agent",
            "version": env!("CARGO_PKG_VERSION"),
        },
        "authMethods": [],
    })
}

pub(super) fn start_of(method: &str, params: &Value) -> Result<Start, String> {
    let cwd = params
        .get("cwd")
        .and_then(Value::as_str)
        .filter(|c| !c.is_empty())
        .map(PathBuf::from);
    if let Some(cwd) = &cwd {
        if !cwd.is_absolute() {
            return Err("cwd must be an absolute path.".into());
        }
    }
    let meta = params
        .get("_meta")
        .filter(|m| m.is_object())
        .cloned()
        .unwrap_or_else(|| json!({}));
    if method == "session/load" {
        let id = params
            .get("sessionId")
            .and_then(Value::as_str)
            .filter(|i| !i.is_empty())
            .ok_or("session/load needs sessionId.")?;
        return Ok(Start {
            cwd,
            load: Some(id.to_string()),
            meta,
        });
    }
    if cwd.is_none() {
        return Err("session/new needs cwd.".into());
    }
    Ok(Start {
        cwd,
        load: None,
        meta,
    })
}

pub(super) fn prompt_text(params: &Value) -> String {
    match params.get("prompt") {
        Some(Value::String(text)) => text.clone(),
        Some(Value::Array(blocks)) => blocks
            .iter()
            .filter(|b| b.get("type").and_then(Value::as_str) == Some("text"))
            .filter_map(|b| b.get("text").and_then(Value::as_str))
            .collect::<Vec<_>>()
            .join("\n"),
        _ => String::new(),
    }
}

pub(super) fn outbox_of(params: &Value) -> Option<&str> {
    params
        .get("_meta")?
        .get("outbox")?
        .as_str()
        .filter(|o| !o.is_empty())
}

pub(super) fn stop_reason(stop: Stop) -> &'static str {
    match stop {
        Stop::Done | Stop::Error => "end_turn",
        Stop::Interrupted => "cancelled",
        Stop::MaxSteps => "max_turn_requests",
        Stop::Budget => "max_tokens",
        Stop::Loop => "refusal",
    }
}

pub(super) fn usage(outcome: &Outcome) -> Value {
    let usage = &outcome.usage;
    json!({
        "inputTokens": usage.input,
        "outputTokens": usage.output,
        "cachedReadTokens": usage.cached,
        "thoughtTokens": usage.reasoning,
        "totalTokens": usage.input.saturating_add(usage.output),
    })
}

fn select(id: &str, name: &str, current: &str, values: &[(String, String)]) -> Value {
    json!({
        "id": id,
        "name": name,
        "type": "select",
        "currentValue": current,
        "options": values
            .iter()
            .map(|(value, label)| json!({"value": value, "name": label}))
            .collect::<Vec<_>>(),
    })
}

pub(super) fn options(model: &str, mode: Mode, effort: Option<Effort>, models: &[String]) -> Value {
    let mut names: Vec<String> = models.to_vec();
    if !names.iter().any(|m| m == model) {
        names.insert(0, model.to_string());
    }
    let models: Vec<(String, String)> = names.into_iter().map(|m| (m.clone(), m)).collect();
    let mut modes: Vec<(String, String)> = [
        ("plan", "Plan"),
        ("ask", "Ask"),
        ("edits", "Edits"),
        ("auto", "Auto"),
    ]
    .into_iter()
    .map(|(v, n)| (v.to_string(), n.to_string()))
    .collect();
    if mode == Mode::Full {
        modes.push(("full".into(), "Full".into()));
    }
    let mut efforts: Vec<(String, String)> =
        [Effort::Low, Effort::Medium, Effort::High, Effort::Off]
            .into_iter()
            .map(|e| (e.name().to_string(), e.name().to_string()))
            .collect();
    let current = effort.map_or("default", Effort::name);
    if effort.is_none() {
        efforts.insert(0, ("default".into(), "The model's own".into()));
    }
    json!([
        select("model", "Model", model, &models),
        select("mode", "Mode", mode.name(), &modes),
        select("effort", "Effort", current, &efforts),
    ])
}

pub(super) fn replay(records: &[Record]) -> Vec<Value> {
    let chunk = |kind: &str, text: &str| json!({"sessionUpdate": kind, "content": {"type": "text", "text": text}});
    let mut updates = Vec::new();
    for record in records {
        match &record.line {
            Line::User { text, .. } => updates.push(chunk("user_message_chunk", text)),
            Line::Assistant { blocks, .. } => {
                for block in blocks {
                    match block {
                        Block::Thinking { text } => {
                            updates.push(chunk("agent_thought_chunk", text))
                        }
                        Block::Text { text } => updates.push(chunk("agent_message_chunk", text)),
                        _ => {}
                    }
                }
            }
            _ => {}
        }
    }
    updates
}

pub(super) fn kind_of(tool: &str) -> &'static str {
    match tool {
        "Read" => "read",
        "Write" | "Edit" => "edit",
        "Bash" => "execute",
        "Grep" | "Glob" => "search",
        "WebFetch" => "fetch",
        _ => "other",
    }
}

pub(super) fn context(out: &Out, session: &str, used: u64, size: u64) {
    out.notify(
        "session/update",
        json!({"sessionId": session, "update": {
            "sessionUpdate": "usage_update",
            "used": used,
            "size": size,
        }}),
    )
}

pub(super) fn event(out: &Out, session: &str, window: u64, event: Event) {
    let update = |body: Value| {
        out.notify(
            "session/update",
            json!({"sessionId": session, "update": body}),
        )
    };
    match event {
        Event::Text(text) => update(json!({
            "sessionUpdate": "agent_message_chunk",
            "content": {"type": "text", "text": text},
        })),
        Event::Reasoning(text) => update(json!({
            "sessionUpdate": "agent_thought_chunk",
            "content": {"type": "text", "text": text},
        })),
        Event::ToolUse { id, name, input } => update(json!({
            "sessionUpdate": "tool_call",
            "toolCallId": id,
            "title": name,
            "kind": kind_of(name),
            "status": "in_progress",
            "rawInput": input,
        })),
        Event::ToolResult { id, content, error } => update(json!({
            "sessionUpdate": "tool_call_update",
            "toolCallId": id,
            "status": if error { "failed" } else { "completed" },
            "content": [{"type": "content", "content": {"type": "text", "text": content}}],
        })),
        Event::Note { kind, text } => out.notify(
            "_notchling/note",
            json!({"sessionId": session, "kind": kind, "text": text}),
        ),
        Event::Usage(usage) => update(json!({
            "sessionUpdate": "usage_update",
            "used": usage.input.saturating_add(usage.output),
            "size": window,
            "_meta": {
                "inputTokens": usage.input,
                "cachedReadTokens": usage.cached,
                "outputTokens": usage.output,
                "thoughtTokens": usage.reasoning,
                "cost": usage.cost,
            },
        })),
    }
}
