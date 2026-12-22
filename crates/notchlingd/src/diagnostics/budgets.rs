use serde_json::{json, Value};
use std::collections::BTreeMap;

pub const BUILT_IN: &str = include_str!("../../../../perf-budgets.toml");
pub const MB: f64 = 1_000_000.0;
pub const START_WINDOW_SECS: u64 = 3600;

pub const NAMES: [&str; 8] = [
    "cold_start_ms",
    "app_memory_start_mb",
    "app_memory_day_mb",
    "idle_cpu_chat_percent",
    "daemon_memory_mb",
    "chat_scroll_frame_minstructions",
    "app_binary_mb",
    "daemon_binary_mb",
];

pub type Budgets = BTreeMap<String, f64>;

pub fn parse(text: &str) -> Result<Budgets, String> {
    let mut budgets = Budgets::new();
    let mut in_table = false;
    for (n, raw) in text.lines().enumerate() {
        let line = raw.split('#').next().unwrap_or_default().trim();
        if line.is_empty() {
            continue;
        }
        if let Some(table) = line.strip_prefix('[').and_then(|l| l.strip_suffix(']')) {
            in_table = table.trim() == "budgets";
            if !in_table {
                return Err(format!("line {} has a table other than [budgets]", n + 1));
            }
            continue;
        }
        let (name, value) = line
            .split_once('=')
            .ok_or_else(|| format!("line {} is not name = number", n + 1))?;
        let name = name.trim();
        if !in_table || !NAMES.contains(&name) {
            return Err(format!("line {} has the unknown budget {name}", n + 1));
        }
        let value: f64 = value
            .trim()
            .replace('_', "")
            .parse()
            .ok()
            .filter(|v: &f64| v.is_finite() && *v > 0.0)
            .ok_or_else(|| format!("{name} is not a number above zero"))?;
        if budgets.insert(name.to_string(), value).is_some() {
            return Err(format!("{name} has a second value"));
        }
    }
    match NAMES.iter().find(|name| !budgets.contains_key(**name)) {
        Some(name) => Err(format!("there is no budget for {name}")),
        None => Ok(budgets),
    }
}

pub fn built_in() -> Budgets {
    parse(BUILT_IN).unwrap_or_default()
}

fn number(report: &Value, path: &[&str]) -> Option<f64> {
    path.iter()
        .try_fold(report, |v, key| v.get(*key))
        .and_then(Value::as_f64)
}

fn mb(report: &Value, path: &[&str]) -> Option<f64> {
    number(report, path).map(|bytes| bytes / MB)
}

fn memory_mb(report: &Value, who: &str) -> Option<f64> {
    mb(report, &[who, "footprintBytes"]).or_else(|| mb(report, &[who, "residentBytes"]))
}

enum Reading {
    Value(f64),
    Missing(&'static str),
}

fn reading(report: &Value, name: &str) -> Reading {
    let app_up = report.get("app").is_some_and(Value::is_object);
    let missing = if app_up { "unread" } else { "no_app" };
    let some = |v: Option<f64>, why: &'static str| v.map_or(Reading::Missing(why), Reading::Value);
    let young =
        number(report, &["app", "uptimeSecs"]).is_some_and(|s| s < START_WINDOW_SECS as f64);
    match name {
        "app_memory_start_mb" if !young => Reading::Missing("age"),
        "app_memory_day_mb" if young => Reading::Missing("age"),
        "app_memory_start_mb" | "app_memory_day_mb" => some(memory_mb(report, "app"), missing),
        "idle_cpu_chat_percent" => some(number(report, &["app", "cpuPercent"]), missing),
        "app_binary_mb" => some(mb(report, &["app", "binaryBytes"]), missing),
        "daemon_memory_mb" => some(memory_mb(report, "daemon"), "unread"),
        "daemon_binary_mb" => some(mb(report, &["daemon", "binaryBytes"]), "unread"),
        _ => Reading::Missing("bench"),
    }
}

fn round2(v: f64) -> f64 {
    (v * 100.0).round() / 100.0
}

pub fn evaluate(report: &Value, budgets: &Budgets) -> Value {
    let (mut over, mut ok, mut skipped) = (Vec::new(), Vec::new(), Vec::new());
    for (name, limit) in budgets {
        match reading(report, name) {
            Reading::Missing(why) => skipped.push(json!({"name": name, "why": why})),
            Reading::Value(measured) => {
                let row = json!({"name": name, "limit": limit, "measured": round2(measured)});
                if measured > *limit {
                    over.push(row)
                } else {
                    ok.push(row)
                }
            }
        }
    }
    json!({"over": over, "ok": ok, "skipped": skipped})
}

pub fn is_over(check: &Value) -> bool {
    check["over"]
        .as_array()
        .is_some_and(|rows| !rows.is_empty())
}
