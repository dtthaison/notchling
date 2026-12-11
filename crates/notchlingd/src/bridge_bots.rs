use crate::bots_personal_ops::PersonalOps;
use crate::op_group::OpGroup;
use notchling_engine::bridge::wire::BridgeFailure;
use notchling_local_api::{ops, ApiError, ErrorCode};
use serde_json::{json, Value};

const NO_BOTS: &str = "This Mac has no bots.";

fn fail(e: ApiError) -> BridgeFailure {
    match e.code {
        ErrorCode::Internal => BridgeFailure::internal(e.message),
        _ => BridgeFailure::invalid(e.message),
    }
}

fn run(personal: &PersonalOps, op: &str, args: &Value) -> Result<Value, BridgeFailure> {
    personal
        .call(&crate::bridge_backend::bridge_caller(), op, args)
        .map_err(fail)
}

fn scoped(args: &Value) -> Value {
    let mut out = json!({"bot": args["bot"]});
    if let Some(org) = args.get("organization").filter(|v| v.is_string()) {
        out["organization"] = org.clone();
    }
    out
}

pub fn call(
    personal: Option<&PersonalOps>,
    op: &str,
    args: &Value,
) -> Result<Value, BridgeFailure> {
    let personal = personal.ok_or_else(|| BridgeFailure::invalid(NO_BOTS))?;
    match op {
        "bots.memory" => memory(personal, args),
        "bots.journal" => {
            let mut a = scoped(args);
            if let Some(day) = args.get("day").filter(|v| v.is_string()) {
                a["day"] = day.clone();
            }
            let got = run(personal, ops::BOTS_JOURNAL, &a)?;
            Ok(json!({
                "bot": got["bot"],
                "day": got["day"],
                "days": got["days"],
                "steps": got["steps"],
            }))
        }
        "bots.stopAll" => stop_all(personal),
        "bots.secrets" => secrets(personal, args),
        "bots.secrets.revoke" => {
            let mut a = scoped(args);
            if let Some(entry) = args.get("entry").filter(|v| v.is_string()) {
                a["entry"] = entry.clone();
            }
            let got = run(personal, ops::BOTS_SECRET_REVOKE, &a)?;
            Ok(json!({"revoked": got["revoked"]}))
        }
        other => Err(BridgeFailure::invalid(format!("No such op \"{other}\"."))),
    }
}

fn secret_rule(r: &Value) -> Value {
    let mut out = json!({
        "entry": r["entry"],
        "connector": r["connector"],
        "owner": r["owner"]["kind"],
        "usesThisWeek": r["uses_this_week"],
        "ownerTurnsOnly": r["owner_turns_only"],
        "tainted": r["tainted"],
    });
    for (from, to) in [("until_ms", "until"), ("last_use_ms", "lastUse")] {
        if let Some(v) = r.get(from).filter(|v| v.is_number()) {
            out[to] = v.clone();
        }
    }
    out
}

fn secrets(personal: &PersonalOps, args: &Value) -> Result<Value, BridgeFailure> {
    let got = run(personal, ops::BOTS_SECRET_LIST, &scoped(args))?;
    let rules: Vec<Value> = got["rules"]
        .as_array()
        .map(|rows| rows.iter().map(secret_rule).collect())
        .unwrap_or_default();
    Ok(json!({"bot": args["bot"], "rules": rules, "owned": got["owned"]}))
}

fn memory(personal: &PersonalOps, args: &Value) -> Result<Value, BridgeFailure> {
    let a = scoped(args);
    let mem = run(personal, ops::BOTS_MEMORY_GET, &a)?;
    let eps = run(personal, ops::BOTS_MEMORY_EPISODES, &a)?;
    let entries: Vec<Value> = mem["entries"]
        .as_array()
        .map(|rows| {
            rows.iter()
                .map(
                    |e| json!({"id": e["id"], "text": e["text"], "core": e["core"], "at": e["at"]}),
                )
                .collect()
        })
        .unwrap_or_default();
    let mut episodes: Vec<Value> = eps["episodes"].as_array().cloned().unwrap_or_default();
    episodes.sort_by_key(|e| std::cmp::Reverse(e["when"].as_i64().unwrap_or(0)));
    Ok(json!({"bot": mem["bot"], "entries": entries, "episodes": episodes}))
}

fn stop_all(personal: &PersonalOps) -> Result<Value, BridgeFailure> {
    let listed = run(personal, ops::BOTS_PERSONAL_LIST, &json!({}))?;
    let mut stopped = 0;
    for b in listed["bots"].as_array().cloned().unwrap_or_default() {
        let args = json!({"bot": b["bot"], "organization": b["organization"]});
        if let Ok(v) = run(personal, ops::BOTS_PERSONAL_STOP, &args) {
            if !v["stopped"].is_null() {
                stopped += 1;
            }
        }
    }
    Ok(json!({"stopped": stopped}))
}

#[cfg(test)]
#[path = "bridge_bots_tests.rs"]
mod tests;
