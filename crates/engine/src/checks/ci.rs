use serde_json::{Map, Value};
use std::collections::{BTreeMap, BTreeSet};

pub const PR: &str = "pr";
pub const TRAIN: &str = "train";
pub const REPRO: &str = "repro";
pub const ROLES: &[&str] = &[PR, TRAIN, REPRO];
pub const MAX_NAMES: usize = 50;

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Ci {
    pub pr: BTreeMap<String, Vec<String>>,
    pub train: BTreeMap<String, Vec<String>>,
    pub repro: BTreeMap<String, String>,
}

impl Ci {
    pub fn is_empty(&self) -> bool {
        self.pr.is_empty() && self.train.is_empty() && self.repro.is_empty()
    }

    pub fn of_set(&self, set: &str) -> BTreeMap<String, Vec<String>> {
        let mut out = BTreeMap::new();
        if let Some(names) = self.pr.get(set) {
            out.insert(PR.to_string(), names.clone());
        }
        if let Some(names) = self.train.get(set) {
            out.insert(TRAIN.to_string(), names.clone());
        }
        if let Some(name) = self.repro.get(set) {
            out.insert(REPRO.to_string(), vec![name.clone()]);
        }
        out
    }
}

pub fn check_name_ok(text: &str) -> bool {
    (1..=100).contains(&text.len())
        && !text.starts_with(' ')
        && !text.ends_with(' ')
        && text
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"_. /-".contains(&b))
}

fn role_map<'a>(
    map: &'a Map<String, Value>,
    role: &str,
) -> Result<Option<&'a Map<String, Value>>, String> {
    match map.get(role) {
        None => Ok(None),
        Some(Value::Object(inner)) => Ok(Some(inner)),
        Some(_) => Err(format!("ci.{role} must be an object of set names")),
    }
}

fn known(set: &str, role: &str, sets: &BTreeSet<&str>) -> Result<(), String> {
    if sets.contains(set) {
        Ok(())
    } else {
        Err(format!("ci.{role} names an unknown set: {set}"))
    }
}

fn names_of(value: &Value, at: &str) -> Result<Vec<String>, String> {
    let bad = || format!("{at} must be a list of CI check names");
    let items = value.as_array().ok_or_else(bad)?;
    items
        .iter()
        .map(|v| {
            v.as_str()
                .filter(|s| check_name_ok(s))
                .map(str::to_string)
                .ok_or_else(bad)
        })
        .collect()
}

fn list_role(
    map: &Map<String, Value>,
    role: &str,
    sets: &BTreeSet<&str>,
) -> Result<BTreeMap<String, Vec<String>>, String> {
    let mut out = BTreeMap::new();
    let Some(inner) = role_map(map, role)? else {
        return Ok(out);
    };
    let mut seen = BTreeSet::new();
    for (set, value) in inner {
        known(set, role, sets)?;
        let names = names_of(value, &format!("ci.{role}.{set}"))?;
        for name in &names {
            if !seen.insert(name.clone()) {
                return Err(format!("ci.{role} lists a check twice: {name}"));
            }
        }
        out.insert(set.clone(), names);
    }
    if seen.len() > MAX_NAMES {
        return Err(format!("ci.{role} has more than {MAX_NAMES} checks"));
    }
    Ok(out)
}

pub fn parse(
    value: &Value,
    sets: &BTreeSet<&str>,
    unknown: &mut Vec<String>,
) -> Result<Ci, String> {
    let Some(map) = value.as_object() else {
        return Err("ci must be an object".to_string());
    };
    for key in map.keys() {
        if !ROLES.contains(&key.as_str()) {
            unknown.push(format!("ci.{key}"));
        }
    }
    let pr = list_role(map, PR, sets)?;
    let train = list_role(map, TRAIN, sets)?;
    let mut repro = BTreeMap::new();
    if let Some(inner) = role_map(map, REPRO)? {
        if inner.len() > 1 {
            return Err("ci.repro takes one set".to_string());
        }
        for (set, value) in inner {
            known(set, REPRO, sets)?;
            let name = value
                .as_str()
                .filter(|s| check_name_ok(s))
                .ok_or_else(|| format!("ci.repro.{set} must be a CI check name"))?;
            repro.insert(set.clone(), name.to_string());
        }
    }
    Ok(Ci { pr, train, repro })
}

#[cfg(test)]
#[path = "ci_tests.rs"]
mod ci_tests;
