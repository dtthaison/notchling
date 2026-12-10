use serde::Serialize;
use serde_json::{json, Map, Value};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;

use super::files::{read_bytes_under, MAX_SCRIPT};
use std::path::Path;

pub const CONFIG_PATH: &str = ".notchling/checks.json";
pub const DEFAULT_BUDGET_SECONDS: u64 = 60;
pub const MAX_BUDGET_SECONDS: u64 = 14_400;
pub const MAX_STEPS: usize = 64;
pub const MAX_ARGS: usize = 256;

const SHELLS: &[&str] = &["sh", "bash", "zsh", "dash", "ksh", "fish", "csh", "tcsh"];
const TOP_KEYS: &[&str] = &[
    "version", "sets", "packages", "gate", "env", "network", "evals", "writes",
];
const SET_KEYS: &[&str] = &["extends", "budgetSeconds", "steps"];
const STEP_KEYS: &[&str] = &["id", "run", "layer", "timeoutSeconds", "machines"];

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Step {
    pub id: String,
    pub run: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub layer: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub timeout_seconds: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SetDef {
    pub extends: Option<String>,
    pub budget_seconds: Option<u64>,
    pub steps: Vec<Step>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ChecksFile {
    pub sets: BTreeMap<String, SetDef>,
    pub env_pass: Vec<String>,
    pub vault: Vec<String>,
    pub network: bool,
    pub writes: Vec<String>,
    pub unknown: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ResolvedSet {
    pub name: String,
    pub budget_seconds: u64,
    pub steps: Vec<Step>,
    pub env_pass: Vec<String>,
    pub network: bool,
    pub writes: Vec<String>,
    pub scripts: BTreeMap<String, String>,
}

fn strings(value: &Value, what: &str) -> Result<Vec<String>, String> {
    let Some(items) = value.as_array() else {
        return Err(format!("{what} must be a list of strings"));
    };
    items
        .iter()
        .map(|v| {
            v.as_str()
                .map(str::to_string)
                .ok_or_else(|| format!("{what} must be a list of strings"))
        })
        .collect()
}

fn note_unknown(map: &Map<String, Value>, known: &[&str], at: &str, out: &mut Vec<String>) {
    for key in map.keys() {
        if !known.contains(&key.as_str()) {
            out.push(if at.is_empty() {
                key.clone()
            } else {
                format!("{at}.{key}")
            });
        }
    }
}

fn is_shell_string(run: &[String]) -> bool {
    let Some(program) = run.first() else {
        return false;
    };
    let base = program.rsplit('/').next().unwrap_or(program);
    let base = if base == "env" {
        run.get(1)
            .map(|p| p.rsplit('/').next().unwrap_or(p))
            .unwrap_or("")
    } else {
        base
    };
    SHELLS.contains(&base)
        && run
            .iter()
            .any(|a| a.starts_with('-') && !a.starts_with("--") && a.contains('c'))
}

fn parse_step(value: &Value, at: &str, unknown: &mut Vec<String>) -> Result<Step, String> {
    let Some(map) = value.as_object() else {
        return Err(format!("{at} must be an object"));
    };
    note_unknown(map, STEP_KEYS, at, unknown);
    let id = map
        .get("id")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty() && s.len() <= 64)
        .ok_or_else(|| format!("{at}.id must be a short name"))?
        .to_string();
    let run = match map.get("run") {
        Some(Value::String(_)) => {
            return Err(format!(
                "{at}.run must be a list of arguments, never a shell string"
            ))
        }
        Some(v) => strings(v, &format!("{at}.run"))?,
        None => return Err(format!("{at}.run is missing")),
    };
    if run.is_empty() || run[0].is_empty() {
        return Err(format!("{at}.run must name a program"));
    }
    if run.len() > MAX_ARGS {
        return Err(format!("{at}.run has too many arguments"));
    }
    if run.iter().any(|a| a.contains('\0')) {
        return Err(format!("{at}.run has a NUL byte"));
    }
    if is_shell_string(&run) {
        return Err(format!(
            "{at}.run runs a shell with -c; put the pipeline in a script in the repository"
        ));
    }
    let layer = map.get("layer").and_then(Value::as_str).map(str::to_string);
    let timeout_seconds = match map.get("timeoutSeconds") {
        None => None,
        Some(v) => Some(
            v.as_u64()
                .filter(|n| *n > 0 && *n <= MAX_BUDGET_SECONDS)
                .ok_or_else(|| format!("{at}.timeoutSeconds must be 1 to {MAX_BUDGET_SECONDS}"))?,
        ),
    };
    Ok(Step {
        id,
        run,
        layer,
        timeout_seconds,
    })
}

fn parse_set(name: &str, value: &Value, unknown: &mut Vec<String>) -> Result<SetDef, String> {
    let at = format!("sets.{name}");
    let Some(map) = value.as_object() else {
        return Err(format!("{at} must be an object"));
    };
    note_unknown(map, SET_KEYS, &at, unknown);
    let extends = match map.get("extends") {
        None => None,
        Some(v) => Some(
            v.as_str()
                .ok_or_else(|| format!("{at}.extends must be a set name"))?
                .to_string(),
        ),
    };
    let budget_seconds = match map.get("budgetSeconds") {
        None => None,
        Some(v) => Some(
            v.as_u64()
                .filter(|n| *n > 0 && *n <= MAX_BUDGET_SECONDS)
                .ok_or_else(|| format!("{at}.budgetSeconds must be 1 to {MAX_BUDGET_SECONDS}"))?,
        ),
    };
    let steps = match map.get("steps") {
        None => Vec::new(),
        Some(Value::Array(items)) => items
            .iter()
            .enumerate()
            .map(|(i, s)| parse_step(s, &format!("{at}.steps[{i}]"), unknown))
            .collect::<Result<Vec<_>, _>>()?,
        Some(_) => return Err(format!("{at}.steps must be a list")),
    };
    if steps.len() > MAX_STEPS {
        return Err(format!("{at} has more than {MAX_STEPS} steps"));
    }
    Ok(SetDef {
        extends,
        budget_seconds,
        steps,
    })
}

fn valid_env_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 128
        && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
        && !name.starts_with(|c: char| c.is_ascii_digit())
}

pub fn parse(text: &str) -> Result<ChecksFile, String> {
    let value: Value =
        serde_json::from_str(text).map_err(|e| format!("{CONFIG_PATH} is not JSON: {e}"))?;
    let Some(map) = value.as_object() else {
        return Err(format!("{CONFIG_PATH} must be an object"));
    };
    let mut file = ChecksFile::default();
    note_unknown(map, TOP_KEYS, "", &mut file.unknown);
    match map.get("version") {
        Some(v) if v.as_u64() == Some(1) => {}
        _ => return Err("version must be 1".to_string()),
    }
    let Some(sets) = map.get("sets").and_then(Value::as_object) else {
        return Err("sets must be an object of named sets".to_string());
    };
    for (name, set) in sets {
        if name.is_empty() || name.len() > 64 {
            return Err("a set name must be 1 to 64 characters".to_string());
        }
        let def = parse_set(name, set, &mut file.unknown)?;
        file.sets.insert(name.clone(), def);
    }
    if let Some(env) = map.get("env") {
        let Some(env) = env.as_object() else {
            return Err("env must be an object".to_string());
        };
        note_unknown(env, &["pass", "vault"], "env", &mut file.unknown);
        if let Some(pass) = env.get("pass") {
            file.env_pass = strings(pass, "env.pass")?;
            if let Some(bad) = file.env_pass.iter().find(|n| !valid_env_name(n)) {
                return Err(format!("env.pass has a bad name: {bad}"));
            }
        }
        if let Some(vault) = env.get("vault") {
            file.vault = strings(vault, "env.vault")?;
        }
    }
    file.network = match map.get("network") {
        None => false,
        Some(v) => v
            .as_bool()
            .ok_or_else(|| "network must be true or false".to_string())?,
    };
    if let Some(writes) = map.get("writes") {
        file.writes = strings(writes, "writes")?;
        if let Some(bad) = file.writes.iter().find(|w| !writes_ok(w)) {
            return Err(format!(
                "writes takes folders under ~/ or the project, without ..: {bad}"
            ));
        }
    }
    for (name, def) in &file.sets {
        if let Some(parent) = &def.extends {
            let Some(base) = file.sets.get(parent) else {
                return Err(format!("sets.{name} extends an unknown set: {parent}"));
            };
            if parent == name {
                return Err(format!("sets.{name} extends itself"));
            }
            if base.extends.is_some() {
                return Err(format!(
                    "sets.{name} extends {parent}, which extends another set; extends is one level"
                ));
            }
        }
    }
    file.unknown.sort();
    Ok(file)
}

fn writes_ok(path: &str) -> bool {
    let rel = path.strip_prefix("~/").unwrap_or(path);
    !path.is_empty()
        && !path.starts_with('/')
        && !rel.is_empty()
        && !rel.split('/').any(|p| p == ".." || p.is_empty())
}

pub fn script_args(run: &[String]) -> Vec<String> {
    run.iter()
        .filter(|a| {
            (a.starts_with("./") || (a.contains('/') && !a.starts_with('/')))
                && !a.starts_with('-')
                && !a.contains('=')
        })
        .map(|a| a.trim_start_matches("./").to_string())
        .filter(|a| !a.split('/').any(|p| p == ".." || p.is_empty()))
        .collect()
}

pub fn resolve(
    file: &ChecksFile,
    name: &str,
    script: &dyn Fn(&str) -> Option<Vec<u8>>,
) -> Result<ResolvedSet, String> {
    let def = file
        .sets
        .get(name)
        .ok_or_else(|| format!("no set named {name}"))?;
    let mut steps = Vec::new();
    if let Some(parent) = &def.extends {
        if let Some(base) = file.sets.get(parent) {
            steps.extend(base.steps.iter().cloned());
        }
    }
    steps.extend(def.steps.iter().cloned());
    let mut seen = std::collections::BTreeSet::new();
    for step in &steps {
        if !seen.insert(step.id.clone()) {
            return Err(format!("sets.{name} has two steps named {}", step.id));
        }
    }
    let mut scripts = BTreeMap::new();
    for step in &steps {
        for path in script_args(&step.run) {
            if let Some(bytes) = script(&path) {
                scripts.insert(path, sha256_hex(&bytes));
            }
        }
    }
    Ok(ResolvedSet {
        name: name.to_string(),
        budget_seconds: def.budget_seconds.unwrap_or(DEFAULT_BUDGET_SECONDS),
        steps,
        env_pass: file.env_pass.clone(),
        network: file.network,
        writes: file.writes.clone(),
        scripts,
    })
}

pub fn sha256_hex(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    digest.iter().map(|b| format!("{b:02x}")).collect()
}

pub fn canonical(set: &ResolvedSet) -> String {
    let value = json!({
        "budgetSeconds": set.budget_seconds,
        "env": set.env_pass,
        "name": set.name,
        "network": set.network,
        "scripts": set.scripts,
        "steps": set.steps.iter().map(|s| json!({
            "id": s.id,
            "layer": s.layer,
            "run": s.run,
            "timeoutSeconds": s.timeout_seconds,
        })).collect::<Vec<_>>(),
        "version": 1,
        "writes": set.writes,
    });
    value.to_string()
}

pub fn hash(set: &ResolvedSet) -> String {
    sha256_hex(canonical(set).as_bytes())
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Loaded {
    pub file: Option<ChecksFile>,
    pub error: Option<String>,
    pub sets: Vec<Result<(ResolvedSet, String), (String, String)>>,
}

pub fn load(root: &Path) -> Loaded {
    let Some(bytes) = read_bytes_under(root, CONFIG_PATH, 256 * 1024) else {
        return Loaded {
            file: None,
            error: None,
            sets: Vec::new(),
        };
    };
    let text = String::from_utf8_lossy(&bytes);
    let file = match parse(&text) {
        Ok(f) => f,
        Err(e) => {
            return Loaded {
                file: None,
                error: Some(e),
                sets: Vec::new(),
            }
        }
    };
    let script = |p: &str| read_bytes_under(root, p, MAX_SCRIPT);
    let sets = file
        .sets
        .keys()
        .map(|name| match resolve(&file, name, &script) {
            Ok(set) => {
                let h = hash(&set);
                Ok((set, h))
            }
            Err(e) => Err((name.clone(), e)),
        })
        .collect();
    Loaded {
        file: Some(file),
        error: None,
        sets,
    }
}

#[cfg(test)]
#[path = "config_tests.rs"]
mod config_tests;
