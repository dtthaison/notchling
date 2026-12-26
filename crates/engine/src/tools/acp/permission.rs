use crate::bridge::foreign::PermissionOption;
use crate::transcript::acp::tool_call;
use crate::transcript::model::{DiffKind, ToolCall};
use serde_json::{json, Value};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::OnceLock;
use std::time::{SystemTime, UNIX_EPOCH};

#[derive(Debug, Clone, PartialEq)]
pub struct Permission {
    pub rpc_id: Value,
    asked: String,
    pub call: ToolCall,
    pub options: Vec<PermissionOption>,
}

impl Permission {
    pub fn parse(rpc_id: &Value, params: &Value) -> Option<Permission> {
        let call = params.get("toolCall").filter(|c| c.is_object())?;
        let options = params
            .get("options")
            .and_then(Value::as_array)
            .map(Vec::as_slice)
            .unwrap_or(&[])
            .iter()
            .filter_map(|o| {
                let id = o.get("optionId")?.as_str()?;
                Some(PermissionOption {
                    id: id.to_string(),
                    name: o.get("name").and_then(Value::as_str).unwrap_or(id).into(),
                    kind: o.get("kind").and_then(Value::as_str).unwrap_or("").into(),
                })
            })
            .collect();
        Some(Permission {
            rpc_id: rpc_id.clone(),
            asked: asked_id(rpc_id),
            call: tool_call(call, None),
            options,
        })
    }

    pub fn rpc_text(&self) -> String {
        self.asked.clone()
    }

    pub fn option(&self, id: &str) -> Option<&PermissionOption> {
        self.options.iter().find(|o| o.id == id)
    }

    pub fn to_json(&self) -> Value {
        let mut diff: Vec<Value> = Vec::new();
        let mut bytes = 0;
        for d in &self.call.diff {
            let text = clip(&d.text, MAX_DIFF_LINE_CHARS);
            if diff.len() >= MAX_DIFF_LINES || bytes + text.len() > MAX_DIFF_BYTES {
                break;
            }
            bytes += text.len();
            diff.push(json!({"kind": match d.kind {
                DiffKind::Add => "add",
                DiffKind::Remove => "remove",
                DiffKind::Context => "context",
                DiffKind::Hunk => "hunk",
            }, "text": text}));
        }
        let left = self.call.diff.len() - diff.len();
        if left > 0 {
            diff.push(json!({"kind": "hunk", "text": format!("… {left} more lines not shown")}));
        }
        json!({
            "rpcId": clip(&self.rpc_text(), MAX_TEXT_CHARS),
            "toolName": clip(&self.call.name, MAX_TEXT_CHARS),
            "title": clip(&self.call.title, MAX_TEXT_CHARS),
            "input": clip(&self.call.input, MAX_TEXT_CHARS),
            "diff": diff,
            "options": self.options.iter().take(MAX_OPTIONS).map(|o| json!({
                "id": clip(&o.id, MAX_TEXT_CHARS),
                "name": clip(&o.name, MAX_TEXT_CHARS),
                "kind": clip(&o.kind, MAX_TEXT_CHARS),
            })).collect::<Vec<_>>(),
        })
    }
}

pub const MAX_DIFF_LINES: usize = 400;
pub const MAX_DIFF_BYTES: usize = 128 * 1024;
pub const MAX_DIFF_LINE_CHARS: usize = 1000;
pub const MAX_TEXT_CHARS: usize = 4000;
const MAX_OPTIONS: usize = 20;

pub fn clip(text: &str, max: usize) -> String {
    match text.char_indices().nth(max) {
        None => text.to_string(),
        Some((at, _)) => format!("{}…", &text[..at]),
    }
}

pub fn asked_id(rpc_id: &Value) -> String {
    static STARTED: OnceLock<u128> = OnceLock::new();
    static ASKED: AtomicU64 = AtomicU64::new(0);
    let started = STARTED.get_or_init(|| {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |since| since.as_nanos())
    });
    let count = ASKED.fetch_add(1, Ordering::Relaxed);
    format!("{}~{started:x}-{count:x}", rpc_text(rpc_id))
}

fn rpc_text(id: &Value) -> String {
    match id {
        Value::String(s) => s.clone(),
        other => other.to_string(),
    }
}

#[cfg(test)]
#[path = "permission_tests.rs"]
mod tests;
