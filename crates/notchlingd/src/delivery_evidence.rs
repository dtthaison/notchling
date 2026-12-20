use notchling_engine::delivery::autonomy;
use notchling_engine::delivery::config::Config;
use notchling_engine::delivery::earned::{self, Hold};
use notchling_engine::delivery::evidence::{self, Blocker, Item};
use notchling_engine::delivery::tier::Tier;
use notchling_locale::delivery as words;
use serde_json::{json, Value};

fn item_value(item: Item) -> Value {
    json!({"item": item, "text": item.title()})
}

fn blocker_value(blocker: Blocker) -> Value {
    json!({"blocker": blocker, "text": blocker.title()})
}

pub fn autonomy(config: &Config, holds: &[Hold]) -> Value {
    let tiers: Vec<Value> = [Tier::T0, Tier::T1, Tier::T2]
        .into_iter()
        .map(|tier| {
            let verdict = evidence::judge(config, tier, &evidence::wired(config, tier), holds);
            let have: Vec<Value> = Item::ALL
                .into_iter()
                .filter(|item| !verdict.missing.contains(item))
                .map(item_value)
                .collect();
            let missing: Vec<Value> = verdict.missing.iter().copied().map(item_value).collect();
            let blockers: Vec<Value> = verdict
                .blockers
                .iter()
                .copied()
                .map(blocker_value)
                .collect();
            json!({
                "tier": tier,
                "alone": verdict.alone,
                "needsPerson": tier != Tier::T2 && earned::needs_person(holds, tier),
                "have": have,
                "missing": missing,
                "blockers": blockers,
            })
        })
        .collect();
    let why: Vec<Value> = evidence::repo_blockers(config)
        .into_iter()
        .map(blocker_value)
        .collect();
    json!({
        "phase": config.phase,
        "app": config.delivery_app_id.is_some(),
        "repoLevel": autonomy::from_config(config),
        "repoWhy": why,
        "tiers": tiers,
    })
}

pub fn autonomy_reply(reply: &Value) -> String {
    if reply.get("dryRun").and_then(Value::as_bool) == Some(true) {
        return words::autonomy_dry_run().to_string();
    }
    let project = reply
        .get("project")
        .and_then(Value::as_str)
        .unwrap_or_default();
    let tier = reply
        .get("tier")
        .and_then(Value::as_str)
        .unwrap_or_default();
    match reply.get("recorded").and_then(Value::as_bool) {
        Some(true) => words::autonomy_recorded(tier, project),
        Some(false) => words::autonomy_already(tier, project),
        None => serde_json::to_string_pretty(reply).unwrap_or_default(),
    }
}

fn texts(list: Option<&Value>) -> Vec<String> {
    list.and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(|v| v.get("text").and_then(Value::as_str))
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default()
}

pub fn lines(row: &Value) -> Vec<String> {
    let Some(view) = row.get("autonomy").filter(|v| v.is_object()) else {
        return Vec::new();
    };
    let level = view
        .get("repoLevel")
        .and_then(Value::as_str)
        .and_then(autonomy::Level::parse)
        .unwrap_or_default();
    let phase = view
        .get("phase")
        .and_then(Value::as_u64)
        .unwrap_or_default();
    let mut out = vec![format!(
        "  {}",
        words::autonomy_repo(level.title(), &phase.to_string())
    )];
    let why = texts(view.get("repoWhy"));
    if !why.is_empty() {
        out.push(format!("  {}", words::autonomy_why(&why.join(" "))));
    }
    let project = row
        .get("project")
        .and_then(Value::as_str)
        .unwrap_or_default();
    let mut held = false;
    for tier in view
        .get("tiers")
        .and_then(Value::as_array)
        .map_or(&[][..], Vec::as_slice)
    {
        let name = tier.get("tier").and_then(Value::as_str).unwrap_or_default();
        if tier.get("alone").and_then(Value::as_bool) == Some(true) {
            out.push(format!("  {}", words::autonomy_tier_alone(name)));
        } else {
            let why = texts(tier.get("blockers")).join(" ");
            out.push(format!("  {}", words::autonomy_tier_waits(name, &why)));
        }
        let missing = texts(tier.get("missing"));
        if !missing.is_empty() && name != "T2" {
            out.push(format!(
                "    {}",
                words::autonomy_missing(&missing.join(", "))
            ));
        }
        held |= tier.get("needsPerson").and_then(Value::as_bool) == Some(true);
    }
    if held {
        out.push(format!("  {}", words::autonomy_reset_hint(project)));
    }
    out
}
