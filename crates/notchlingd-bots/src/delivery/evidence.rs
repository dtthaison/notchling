use crate::autonomy_ops::why_values;
use notchling_locale::delivery as words;
use notchling_work::delivery::autonomy::{self, Conditions, Level};
use notchling_work::delivery::config::Config;
use notchling_work::delivery::evidence::{self, Item};
use notchling_work::delivery::tier::Tier;
use serde_json::{json, Value};

fn item_value(item: Item) -> Value {
    json!({"item": item, "text": item.title()})
}

fn sample_paths(tier: Tier) -> &'static [&'static str] {
    match tier {
        Tier::T0 => &["docs/"],
        Tier::T1 | Tier::T2 => &["crates/"],
    }
}

pub fn autonomy(config: &Config, conditions: &Conditions) -> Value {
    let level = autonomy::from_config(config, conditions);
    let tiers: Vec<Value> = [Tier::T0, Tier::T1, Tier::T2]
        .into_iter()
        .map(|tier| {
            let facts = evidence::wired(sample_paths(tier));
            let verdict = evidence::judge(config, conditions, tier, level, false, &facts);
            let have: Vec<Value> = Item::ALL
                .into_iter()
                .filter(|item| !verdict.missing.contains(item))
                .map(item_value)
                .collect();
            let missing: Vec<Value> = verdict.missing.iter().copied().map(item_value).collect();
            json!({
                "tier": tier,
                "alone": verdict.alone,
                "have": have,
                "missing": missing,
                "blockers": why_values(&verdict.blockers),
            })
        })
        .collect();
    json!({
        "phase": config.phase,
        "conditions": conditions,
        "repoLevel": level,
        "repoWhy": why_values(&evidence::repo_blockers(config, conditions)),
        "tiers": tiers,
    })
}

fn level_at(value: Option<&Value>) -> &'static str {
    let level = value
        .and_then(Value::as_str)
        .and_then(Level::parse)
        .unwrap_or_default();
    notchling_agent::words::autonomy_title(level)
}

pub fn autonomy_reply(reply: &Value) -> String {
    let change = reply.get("change").cloned().unwrap_or(Value::Null);
    let text = |key: &str| change.get(key).and_then(Value::as_str).unwrap_or_default();
    let pull = change
        .get("pr")
        .and_then(Value::as_u64)
        .unwrap_or_default()
        .to_string();
    let from = level_at(change.get("from"));
    let to = level_at(change.get("to"));
    if reply.get("dryRun").and_then(Value::as_bool) == Some(true) {
        return words::autonomy_dry_run(from, to);
    }
    if reply.get("recorded").and_then(Value::as_bool) != Some(true) {
        return serde_json::to_string_pretty(reply).unwrap_or_default();
    }
    if change.get("from") == change.get("to") {
        words::autonomy_already(&pull, text("project"))
    } else {
        words::autonomy_recorded(&pull, text("project"), from, to)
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

pub fn review_lines(reply: &Value) -> Vec<String> {
    let rows = reply.get("reviews").and_then(Value::as_array);
    rows.map_or(&[][..], Vec::as_slice)
        .iter()
        .map(|row| {
            let text = |key: &str| row.get(key).and_then(Value::as_str);
            let pull = row
                .get("pull")
                .and_then(Value::as_u64)
                .unwrap_or_default()
                .to_string();
            let project = text("project").unwrap_or_default();
            let reviewer = text("reviewer").unwrap_or_else(|| words::review_nobody());
            let author = text("author").unwrap_or_else(|| words::review_unknown());
            let line = match text("why") {
                Some(why) => words::review_line_missing(project, &pull, reviewer, author, why),
                None => words::review_line(project, &pull, reviewer, author),
            };
            format!("  {line}")
        })
        .collect()
}

pub fn shadow_line(row: &Value) -> Option<String> {
    let why = row.get("shadowError").and_then(Value::as_str)?;
    Some(format!("  {}", words::shadow_status(why)))
}

pub fn lines(row: &Value) -> Vec<String> {
    let Some(view) = row.get("autonomy").filter(|v| v.is_object()) else {
        return Vec::new();
    };
    let phase = view
        .get("phase")
        .and_then(Value::as_u64)
        .unwrap_or_default();
    let mut out = vec![format!(
        "  {}",
        words::autonomy_repo(level_at(view.get("repoLevel")), &phase.to_string())
    )];
    let why = texts(view.get("repoWhy"));
    if !why.is_empty() {
        out.push(format!("  {}", words::autonomy_why(&why.join(" "))));
    }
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
    }
    out
}
