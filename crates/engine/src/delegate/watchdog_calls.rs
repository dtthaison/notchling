use serde_json::Value;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Call {
    Open(String),
    Close(String),
    AllClosed,
}

const CODEX_TOOLS: [&str; 4] = [
    "command_execution",
    "mcp_tool_call",
    "web_search",
    "file_change",
];

const ACP_DONE: [&str; 2] = ["completed", "failed"];

fn id_of(value: &Value, key: &str) -> Option<String> {
    value
        .get(key)
        .and_then(Value::as_str)
        .filter(|id| !id.is_empty())
        .map(str::to_owned)
}

fn parsed(text: &str) -> Option<Value> {
    let text = text.trim();
    if !text.starts_with('{') {
        return None;
    }
    serde_json::from_str(text).ok()
}

fn blocks(root: &Value) -> &[Value] {
    root.get("message")
        .and_then(|m| m.get("content"))
        .and_then(Value::as_array)
        .map_or(&[], Vec::as_slice)
}

pub fn tool_line(text: &str) -> Vec<Call> {
    let Some(root) = parsed(text) else {
        return Vec::new();
    };
    let item = root.get("item");
    match root.get("type").and_then(Value::as_str) {
        Some("item.started") => item
            .filter(|item| {
                item.get("type")
                    .and_then(Value::as_str)
                    .is_some_and(|kind| CODEX_TOOLS.contains(&kind))
            })
            .and_then(|item| id_of(item, "id"))
            .map(Call::Open)
            .into_iter()
            .collect(),
        Some("item.completed") => item
            .and_then(|item| id_of(item, "id"))
            .map(Call::Close)
            .into_iter()
            .collect(),
        Some("turn.completed" | "turn.failed" | "result") => vec![Call::AllClosed],
        Some("assistant") => blocks(&root)
            .iter()
            .filter(|b| {
                matches!(
                    b.get("type").and_then(Value::as_str),
                    Some("tool_use" | "server_tool_use")
                )
            })
            .filter_map(|b| id_of(b, "id"))
            .map(Call::Open)
            .collect(),
        Some("user") => blocks(&root)
            .iter()
            .filter(|b| b.get("type").and_then(Value::as_str) == Some("tool_result"))
            .filter_map(|b| id_of(b, "tool_use_id"))
            .map(Call::Close)
            .collect(),
        _ => Vec::new(),
    }
}

pub fn acp_line(text: &str) -> Vec<Call> {
    let Some(root) = parsed(text) else {
        return Vec::new();
    };
    if root
        .get("result")
        .and_then(|r| r.get("stopReason"))
        .is_some()
    {
        return vec![Call::AllClosed];
    }
    if root.get("method").and_then(Value::as_str) != Some("session/update") {
        return Vec::new();
    }
    let Some(update) = root.get("params").and_then(|p| p.get("update")) else {
        return Vec::new();
    };
    let Some(id) = id_of(update, "toolCallId") else {
        return Vec::new();
    };
    let done = update
        .get("status")
        .and_then(Value::as_str)
        .is_some_and(|s| ACP_DONE.contains(&s));
    match update.get("sessionUpdate").and_then(Value::as_str) {
        Some("tool_call") if done => vec![Call::Close(id)],
        Some("tool_call") => vec![Call::Open(id)],
        Some("tool_call_update") if done => vec![Call::Close(id)],
        _ => Vec::new(),
    }
}
