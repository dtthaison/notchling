use super::config::{parse_raw, validate_fields, Config, Problem, FILE, MAX_BYTES};
use serde::Serialize;
use serde_json::{Map, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

pub(super) const TOP_KEYS: [&str; 18] = [
    "version",
    "branch",
    "main",
    "phase",
    "approvers",
    "reviewerApp",
    "authorApps",
    "deliveryAppId",
    "deliveryAppKey",
    "tiers",
    "capabilities",
    "size",
    "bugRepro",
    "checks",
    "train",
    "quarantine",
    "sampling",
    "runners",
];

pub(super) const SECTION_KEYS: [(&str, &[&str]); 9] = [
    (
        "tiers",
        &["t2", "t0", "t0NewOnly", "t1", "tests", "generated"],
    ),
    ("capabilities", &["t2", "t1WithAck"]),
    ("size", &["t0Lines", "t1Lines", "t1Files", "t1Commits"]),
    ("bugRepro", &["issueLabel", "check"]),
    ("checks", &["pr", "train"]),
    (
        "train",
        &["batch", "maxBatch", "timeoutMinutes", "afterLand"],
    ),
    ("quarantine", &["file", "max", "days"]),
    ("sampling", &["perDay", "pauseIfUnsampledDays"]),
    ("runners", &["linux", "windows", "macos", "maxJobs"]),
];

const NO_ORDER: &[&str] = &[];

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum EditError {
    NoSuchKey(String),
    ReadOnly(String),
    BadValue(String),
    Unreadable(Problem),
    Invalid(Problem),
}

impl fmt::Display for EditError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            EditError::NoSuchKey(key) => write!(f, "there is no setting called {key}"),
            EditError::ReadOnly(key) => write!(f, "{key} can't be changed"),
            EditError::BadValue(message) => write!(f, "that value doesn't fit: {message}"),
            EditError::Unreadable(problem) => {
                write!(f, "the current file can't be read: {problem}")
            }
            EditError::Invalid(problem) => write!(f, "the change is not valid: {problem}"),
        }
    }
}

impl std::error::Error for EditError {}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Change {
    pub key: String,
    pub from: Value,
    pub to: Value,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Edit {
    pub path: &'static str,
    pub content: String,
    pub changes: Vec<Change>,
    pub unknown: Vec<String>,
}

pub fn render(config: &Config) -> String {
    let text = match to_value(config) {
        Value::Object(map) => block(&map, 0, &TOP_KEYS),
        other => inline(&other),
    };
    format!("{text}\n")
}

pub fn get(config: &Config, key: &str) -> Result<Value, EditError> {
    let value = to_value(config);
    let value = if key == "budget" || key.starts_with("budget.") {
        with_budget(value)
    } else {
        value
    };
    if key.is_empty() {
        return Ok(value);
    }
    let (parts, _) = locate(key)?;
    parts
        .iter()
        .try_fold(&value, |node, part| node.get(*part))
        .cloned()
        .ok_or_else(|| EditError::NoSuchKey(key.to_string()))
}

pub fn set(current: Option<&str>, key: &str, value: &str) -> Result<Edit, EditError> {
    apply(current, &[(key, value)])
}

pub fn apply(current: Option<&str>, edits: &[(&str, &str)]) -> Result<Edit, EditError> {
    let old = match current {
        None => Config::defaults(),
        Some(text) => parse_raw(text).map_err(EditError::Unreadable)?,
    };
    let before = with_budget(to_value(&old));
    let mut after = before.clone();
    for (key, text) in edits {
        let (parts, slot) = locate(key)?;
        if parts == ["version"] {
            return Err(EditError::ReadOnly(key.to_string()));
        }
        if slot.is_object() {
            return Err(EditError::NoSuchKey(key.to_string()));
        }
        if !assign(&mut after, &parts, parse_value(text, &slot)) {
            return Err(EditError::NoSuchKey(key.to_string()));
        }
    }
    let config: Config = serde_json::from_value(after)
        .map_err(|e| EditError::BadValue(e.to_string().chars().take(200).collect()))?;
    validate_fields(&config).map_err(EditError::Invalid)?;
    let content = render(&config);
    if content.len() > MAX_BYTES {
        return Err(EditError::Invalid(Problem::TooLarge));
    }
    Ok(Edit {
        path: FILE,
        content,
        changes: changes(&before, &with_budget(to_value(&config))),
        unknown: config.unknown_keys(),
    })
}

fn to_value(config: &Config) -> Value {
    serde_json::to_value(config).unwrap_or(Value::Null)
}

fn with_budget(mut value: Value) -> Value {
    if let Some(map) = value.as_object_mut() {
        let slot = map
            .entry("budget")
            .or_insert_with(|| Value::Object(Map::new()));
        if let Some(budget) = slot.as_object_mut() {
            budget.entry("dailyTokens").or_insert(Value::from(0u64));
            budget.entry("weeklyTokens").or_insert(Value::from(0u64));
            budget.entry("dailyDollars").or_insert(Value::from(0.0));
            budget.entry("weeklyDollars").or_insert(Value::from(0.0));
        }
    }
    value
}

fn parse_value(text: &str, slot: &Value) -> Value {
    let parsed = serde_json::from_str::<Value>(text);
    let raw = || Value::String(text.to_string());
    match slot {
        Value::String(_) => match parsed {
            Ok(value @ Value::String(_)) => value,
            _ => raw(),
        },
        Value::Null => match parsed {
            Ok(value @ (Value::Null | Value::String(_))) => value,
            _ => raw(),
        },
        _ => parsed.unwrap_or_else(|_| raw()),
    }
}

fn locate(key: &str) -> Result<(Vec<&str>, Value), EditError> {
    let parts: Vec<&str> = key.split('.').collect();
    let missing = || EditError::NoSuchKey(key.to_string());
    if parts.len() > 2 {
        return Err(missing());
    }
    let defaults = with_budget(to_value(&Config::defaults()));
    let mut node = &defaults;
    for part in &parts {
        node = node.get(*part).ok_or_else(missing)?;
    }
    Ok((parts, node.clone()))
}

fn assign(root: &mut Value, parts: &[&str], value: Value) -> bool {
    let Some((last, parents)) = parts.split_last() else {
        return false;
    };
    let mut node = root;
    for part in parents {
        let Some(next) = node.get_mut(*part) else {
            return false;
        };
        node = next;
    }
    match node.as_object_mut() {
        Some(map) => {
            map.insert((*last).to_string(), value);
            true
        }
        None => false,
    }
}

fn changes(before: &Value, after: &Value) -> Vec<Change> {
    let mut old = BTreeMap::new();
    leaves(before, "", &mut old);
    let mut new = BTreeMap::new();
    leaves(after, "", &mut new);
    let keys: BTreeSet<&String> = old.keys().chain(new.keys()).collect();
    keys.into_iter()
        .filter_map(|key| {
            let from = old.get(key).cloned().unwrap_or(Value::Null);
            let to = new.get(key).cloned().unwrap_or(Value::Null);
            (from != to).then(|| Change {
                key: key.clone(),
                from,
                to,
            })
        })
        .collect()
}

fn leaves(value: &Value, prefix: &str, out: &mut BTreeMap<String, Value>) {
    match value {
        Value::Object(map) => {
            for (key, child) in map {
                let path = if prefix.is_empty() {
                    key.clone()
                } else {
                    format!("{prefix}.{key}")
                };
                leaves(child, &path, out);
            }
        }
        other => {
            out.insert(prefix.to_string(), other.clone());
        }
    }
}

fn section_order(name: &str) -> &'static [&'static str] {
    SECTION_KEYS
        .iter()
        .find(|(section, _)| *section == name)
        .map_or(NO_ORDER, |(_, keys)| *keys)
}

fn ordered<'a>(map: &'a Map<String, Value>, order: &[&str]) -> Vec<(&'a String, &'a Value)> {
    let mut out: Vec<(&String, &Value)> = order
        .iter()
        .filter_map(|name| map.iter().find(|(key, _)| key.as_str() == *name))
        .collect();
    let mut rest: Vec<(&String, &Value)> = map
        .iter()
        .filter(|(key, _)| !order.contains(&key.as_str()))
        .collect();
    rest.sort_by(|a, b| a.0.cmp(b.0));
    out.extend(rest);
    out
}

fn quote(key: &str) -> String {
    Value::String(key.to_string()).to_string()
}

fn is_scalar(value: &Value) -> bool {
    !matches!(value, Value::Array(_) | Value::Object(_))
}

fn inline(value: &Value) -> String {
    match value {
        Value::Array(items) => {
            let parts: Vec<String> = items.iter().map(inline).collect();
            format!("[{}]", parts.join(", "))
        }
        Value::Object(map) => inline_object(map, NO_ORDER),
        other => other.to_string(),
    }
}

fn inline_object(map: &Map<String, Value>, order: &[&str]) -> String {
    if map.is_empty() {
        return "{}".to_string();
    }
    let parts: Vec<String> = ordered(map, order)
        .into_iter()
        .map(|(key, value)| format!("{}: {}", quote(key), inline(value)))
        .collect();
    format!("{{ {} }}", parts.join(", "))
}

fn block(map: &Map<String, Value>, depth: usize, order: &[&str]) -> String {
    if map.values().all(is_scalar) {
        return inline_object(map, order);
    }
    let pad = "  ".repeat(depth + 1);
    let lines: Vec<String> = ordered(map, order)
        .into_iter()
        .map(|(key, value)| {
            let text = match value {
                Value::Object(child) => {
                    let child_order = if depth == 0 {
                        section_order(key)
                    } else {
                        NO_ORDER
                    };
                    block(child, depth + 1, child_order)
                }
                other => inline(other),
            };
            format!("{pad}{}: {text}", quote(key))
        })
        .collect();
    format!("{{\n{}\n{}}}", lines.join(",\n"), "  ".repeat(depth))
}
