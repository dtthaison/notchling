use notchling_local_api::ops;
use serde_json::{json, Value};

use crate::acting::Request;

fn call(op: &'static str, args: Value) -> Request {
    Request { op, args }
}

pub fn profile() -> Request {
    call(ops::COST_PROFILE_GET, json!({}))
}

pub fn preset(name: &str) -> Request {
    call(
        ops::COST_PROFILE_SET,
        json!({ "preset": name, "reset": true }),
    )
}

pub fn pick(role: &str, tool: &str, text: &str) -> Request {
    call(
        ops::COST_PROFILE_SET,
        json!({ "picks": { format!("{role}.{tool}"): text } }),
    )
}

pub fn clear_pick(role: &str, tool: &str) -> Request {
    call(
        ops::COST_PROFILE_SET,
        json!({ "picks": { format!("{role}.{tool}"): Value::Null } }),
    )
}

pub fn habit(key: &str, value: u64) -> Request {
    call(ops::COST_PROFILE_SET, json!({ "habits": { key: value } }))
}

pub fn guard(level: &str) -> Request {
    call(ops::COST_PROFILE_SET, json!({"guard": level}))
}

pub fn delegation(choice: &str) -> Request {
    let order = match super::profile::delegation_tools(choice) {
        Some(tools) => json!(tools),
        None => Value::Null,
    };
    call(ops::COST_PROFILE_SET, json!({ "delegationOrder": order }))
}

pub fn plan(consent: &[String]) -> Request {
    call(ops::COST_SETUP_PLAN, json!({ "consent": consent }))
}

pub fn apply(consent: &[String]) -> Request {
    call(ops::COST_SETUP_APPLY, json!({ "consent": consent }))
}

pub fn undo(tool: &str) -> Request {
    call(ops::COST_SETUP_UNDO, json!({ "tool": tool }))
}

pub fn check() -> Request {
    call(ops::COST_SETUP_CHECK, json!({}))
}

pub fn resolve(id: &str, choice: &str) -> Request {
    call(
        ops::COST_SETUP_CHECK,
        json!({ "resolve": { "id": id, "choice": choice } }),
    )
}

pub fn catalog(tool: &str) -> Request {
    call(ops::CATALOG_GET, json!({ "tool": tool }))
}

pub fn versions() -> Request {
    call(ops::VERSIONS_GET, json!({}))
}

pub const COST_REPORT: &str = "cost.report";

pub fn spend(days: u32) -> Request {
    call(COST_REPORT, json!({ "days": days }))
}
