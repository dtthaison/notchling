use notchling_local_api::{ops, Tier};
use serde_json::{json, Map, Value};

pub const READS: [&str; 3] = [
    ops::BRIDGE_DEVICES,
    ops::BRIDGE_STATUS,
    ops::BRIDGE_TUNNEL_STATUS,
];

const STATUS_KEYS: [&str; 4] = ["state", "port", "tunnelPort", "connections"];
const TUNNEL_KEYS: [&str; 5] = [
    "enabled",
    "configured",
    "connected",
    "last_connection",
    "listening",
];
const KINDS: [&str; 2] = ["ios", "android"];
const TAG_LEN: usize = 8;
const WORD_LEN: usize = 24;

pub fn is_read(op: &str) -> bool {
    READS.contains(&op)
}

pub fn shown(tier: Tier, op: &str, reply: Value) -> Value {
    if tier == Tier::App || !is_read(op) {
        return reply;
    }
    for_agent(op, &reply)
}

pub fn for_agent(op: &str, reply: &Value) -> Value {
    match op {
        ops::BRIDGE_STATUS => keep(reply, &STATUS_KEYS),
        ops::BRIDGE_TUNNEL_STATUS => keep(reply, &TUNNEL_KEYS),
        ops::BRIDGE_DEVICES => devices(reply),
        _ => json!({}),
    }
}

fn keep(reply: &Value, keys: &[&str]) -> Value {
    let mut out = Map::new();
    for key in keys {
        if let Some(value) = reply.get(*key).filter(|v| plain(v)) {
            out.insert((*key).to_string(), value.clone());
        }
    }
    Value::Object(out)
}

fn plain(value: &Value) -> bool {
    match value {
        Value::Null | Value::Bool(_) | Value::Number(_) => true,
        Value::String(text) => {
            text.len() <= WORD_LEN
                && text
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
        }
        _ => false,
    }
}

fn devices(reply: &Value) -> Value {
    let list: Vec<Value> = reply["devices"]
        .as_array()
        .into_iter()
        .flatten()
        .map(device)
        .collect();
    json!({"devices": list})
}

fn device(d: &Value) -> Value {
    json!({
        "tag": tag(d["id"].as_str().unwrap_or_default()),
        "kind": kind(d["platform"].as_str().unwrap_or_default()),
        "paired": true,
        "paired_at": number(&d["paired_at"]),
        "last_seen": number(&d["last_seen"]),
    })
}

pub fn tag(id: &str) -> String {
    id.chars()
        .filter(char::is_ascii_hexdigit)
        .take(TAG_LEN)
        .collect::<String>()
        .to_ascii_lowercase()
}

fn kind(platform: &str) -> &'static str {
    let lower = platform.to_ascii_lowercase();
    KINDS
        .iter()
        .find(|k| **k == lower)
        .copied()
        .unwrap_or("other")
}

fn number(v: &Value) -> Value {
    match v {
        Value::Number(_) => v.clone(),
        _ => Value::Null,
    }
}

#[cfg(test)]
#[path = "bridge_reads_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "bridge_reads_ops_tests.rs"]
mod ops_tests;
