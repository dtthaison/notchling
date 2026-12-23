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
        .call(&crate::cluster_callers::bridge_caller(), op, args)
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
        "bots.actions" => {
            let mut a = scoped(args);
            a["pending"] = json!(true);
            let got = run(personal, ops::BOTS_ACTIONS, &a)?;
            let actions: Vec<Value> = got["actions"]
                .as_array()
                .map(|rows| rows.iter().map(action_card).collect())
                .unwrap_or_default();
            Ok(json!({"bot": got["bot"], "actions": actions}))
        }
        "bots.actionDecide" => {
            let answer = args["answer"].as_str().unwrap_or("");
            if !matches!(answer, "allow_once" | "edit" | "deny") {
                return Err(BridgeFailure::invalid(
                    "answer is allow_once, edit or deny.",
                ));
            }
            let mut a = scoped(args);
            a["id"] = args["actionId"].clone();
            a["answer"] = json!(answer);
            if let Some(p) = args.get("payload").filter(|v| v.is_object()) {
                a["payload"] = p.clone();
            }
            if let Some(sha) = args.get("expectedSha256").filter(|v| v.is_string()) {
                a["expectedSha256"] = sha.clone();
            }
            let got = run(personal, ops::BOTS_ACTION_DECIDE, &a)?;
            Ok(json!({"action": action_card(&got["action"]), "paused": got["paused"]}))
        }
        "bots.secrets" => secrets(personal, args),
        "bots.secrets.revoke" => {
            let mut a = scoped(args);
            if let Some(entry) = args.get("entry").filter(|v| v.is_string()) {
                a["entry"] = entry.clone();
            }
            let got = run(personal, ops::BOTS_SECRET_REVOKE, &a)?;
            Ok(json!({"revoked": got["revoked"]}))
        }
        "media.list" => {
            let mut a = scoped(args);
            if let Some(kind) = args.get("kind").filter(|v| v.is_string()) {
                a["kind"] = kind.clone();
            }
            let got = run(personal, ops::BOTS_MEDIA_LIST, &a)?;
            let items: Vec<Value> = got["items"]
                .as_array()
                .map(|rows| rows.iter().map(media_ref).collect())
                .unwrap_or_default();
            Ok(json!({
                "bot": got["bot"],
                "items": items,
                "usedBytes": got["usedBytes"],
                "maxBytes": got["maxBytes"],
            }))
        }
        "media.thumb" | "media.get" => {
            let mut a = scoped(args);
            a["id"] = args["mediaId"].clone();
            for key in ["size", "offset", "length"] {
                if let Some(n) = args.get(key).filter(|v| v.is_u64()) {
                    a[key] = n.clone();
                }
            }
            let inner = if op == "media.thumb" {
                ops::BOTS_MEDIA_THUMB
            } else {
                ops::BOTS_MEDIA_READ
            };
            let mut got = run(personal, inner, &a)?;
            if let Some(map) = got.as_object_mut() {
                if let Some(id) = map.remove("id") {
                    map.insert("mediaId".into(), id);
                }
            }
            Ok(got)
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

fn media_ref(item: &Value) -> Value {
    let mut out = serde_json::Map::new();
    for key in [
        "id",
        "kind",
        "mime",
        "size",
        "width",
        "height",
        "durationMs",
        "thumbId",
        "name",
        "aiGenerated",
    ] {
        if let Some(v) = item.get(key).filter(|v| !v.is_null()) {
            out.insert(key.into(), v.clone());
        }
    }
    Value::Object(out)
}

fn action_card(a: &Value) -> Value {
    let mut out = serde_json::Map::new();
    for (from, to) in [
        ("id", "id"),
        ("tool", "tool"),
        ("class", "actionClass"),
        ("target", "target"),
        ("payload", "payload"),
        ("payloadSha256", "payloadSha256"),
        ("initiator", "initiator"),
        ("tainted", "tainted"),
        ("private", "private"),
        ("chat", "chat"),
        ("plan", "plan"),
        ("judged", "judged"),
        ("state", "state"),
        ("why", "why"),
        ("at", "at"),
        ("expires", "expires"),
    ] {
        if let Some(v) = a.get(from).filter(|v| !v.is_null()) {
            out.insert(to.into(), v.clone());
        }
    }
    if let Some(v) = a.get("verdict").filter(|v| v.is_object()) {
        let mut verdict = v.clone();
        if let Some(notes) = a.get("verdictNotes").filter(|n| n.is_array()) {
            verdict["notes"] = notes.clone();
        }
        out.insert("verdict".into(), verdict);
    }
    Value::Object(out)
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

#[cfg(any(test, feature = "testkit"))]
#[cfg_attr(
    not(test),
    allow(dead_code, unused_imports, unused_macros, unused_variables)
)]
#[path = "bots_tests.rs"]
pub mod tests;
