use serde::Serialize;
use serde_json::{json, Map, Value};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;

use super::files::{probe_under, read_bytes_under, Probe, MAX_SCRIPT};
use std::path::Path;

pub const CONFIG_PATH: &str = ".notchling/checks.json";
pub const DEFAULT_BUDGET_SECONDS: u64 = 60;
pub const MAX_BUDGET_SECONDS: u64 = 14_400;
pub const MAX_STEPS: usize = 64;
pub const MAX_ARGS: usize = 256;

const SHELLS: &[&str] = &["sh", "bash", "zsh", "dash", "ksh", "fish", "csh", "tcsh"];
const TOP_KEYS: &[&str] = &[
    "version", "sets", "packages", "gate", "env", "network", "evals", "writes", "ci",
];
const SET_KEYS: &[&str] = &["extends", "budgetSeconds", "steps", "network"];
pub const LOOPBACK: &str = "loopback";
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
    #[serde(skip_serializing_if = "Option::is_none")]
    pub machines: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SetDef {
    pub extends: Option<String>,
    pub budget_seconds: Option<u64>,
    pub steps: Vec<Step>,
    pub network: Option<(bool, bool)>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ChecksFile {
    pub sets: BTreeMap<String, SetDef>,
    pub env_pass: Vec<String>,
    pub vault: Vec<String>,
    pub network: bool,
    pub loopback: bool,
    pub writes: Vec<String>,
    pub unknown: Vec<String>,
    pub ci: super::ci::Ci,
    pub ci_error: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ResolvedSet {
    pub name: String,
    pub budget_seconds: u64,
    pub steps: Vec<Step>,
    pub env_pass: Vec<String>,
    pub network: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub loopback: bool,
    pub writes: Vec<String>,
    pub scripts: BTreeMap<String, String>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub ci: BTreeMap<String, Vec<String>>,
}

fn parse_network(value: &Value, at: &str) -> Result<(bool, bool), String> {
    match value {
        Value::Bool(on) => Ok((*on, false)),
        Value::String(word) if word == LOOPBACK => Ok((false, true)),
        _ => Err(format!("{at} must be true, false or \"{LOOPBACK}\"")),
    }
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

const WRAPPERS: &[&str] = &[
    "env",
    "nice",
    "xargs",
    "timeout",
    "gtimeout",
    "sudo",
    "doas",
    "command",
    "exec",
    "nohup",
    "time",
    "stdbuf",
    "caffeinate",
    "arch",
    "ionice",
    "taskset",
    "setsid",
    "chrt",
    "unbuffer",
];

fn base(program: &str) -> &str {
    program.rsplit('/').next().unwrap_or(program)
}

fn wrapper_value(wrapper: &str, flag: &str) -> bool {
    match wrapper {
        "env" => matches!(flag, "-u" | "-C" | "-P"),
        "nice" => flag == "-n",
        "xargs" => matches!(
            flag,
            "-n" | "-I" | "-L" | "-P" | "-s" | "-E" | "-d" | "-J" | "-R" | "-S" | "-a"
        ),
        "timeout" | "gtimeout" => matches!(flag, "-s" | "-k"),
        "sudo" | "doas" => matches!(
            flag,
            "-u" | "-g" | "-C" | "-D" | "-h" | "-p" | "-r" | "-t" | "-U"
        ),
        "stdbuf" | "ionice" => flag.len() == 2,
        "arch" => matches!(flag, "-arch" | "-e" | "-d"),
        "caffeinate" => matches!(flag, "-t" | "-w"),
        _ => false,
    }
}

fn split_string(wrapper: &str, flag: &str) -> bool {
    wrapper == "env" && (flag.starts_with("-S") || flag.starts_with("--split-string"))
}

pub fn real_program(run: &[String]) -> Result<usize, String> {
    let mut i = 0;
    loop {
        let Some(program) = run.get(i) else {
            return Ok(i);
        };
        let wrapper = base(program);
        if !WRAPPERS.contains(&wrapper) {
            return Ok(i);
        }
        i += 1;
        let mut positional = usize::from(matches!(wrapper, "timeout" | "gtimeout" | "taskset"));
        while let Some(arg) = run.get(i) {
            if arg == "--" {
                i += 1;
                break;
            }
            if split_string(wrapper, arg) {
                return Err("runs env -S, which splits a string like a shell".to_string());
            }
            if arg.starts_with('-') && arg.len() > 1 {
                i += if wrapper_value(wrapper, arg) { 2 } else { 1 };
                continue;
            }
            if wrapper == "env" && arg.contains('=') {
                i += 1;
                continue;
            }
            if positional > 0 {
                positional -= 1;
                i += 1;
                continue;
            }
            break;
        }
    }
}

pub(crate) fn is_shell_string(run: &[String]) -> Result<bool, String> {
    let i = real_program(run)?;
    let Some(program) = run.get(i) else {
        return Ok(false);
    };
    if !SHELLS.contains(&base(program)) {
        return Ok(false);
    }
    let mut j = i + 1;
    while let Some(arg) = run.get(j) {
        if arg == "--" || arg == "-" || !(arg.starts_with('-') || arg.starts_with('+')) {
            break;
        }
        if matches!(
            arg.as_str(),
            "-o" | "+o" | "-O" | "+O" | "--rcfile" | "--init-file"
        ) {
            j += 2;
            continue;
        }
        if !arg.starts_with("--") && arg[1..].contains('c') {
            return Ok(true);
        }
        j += 1;
    }
    Ok(false)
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
    if is_shell_string(&run).map_err(|e| format!("{at}.run {e}"))? {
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
    let machines = match map.get("machines") {
        None => None,
        Some(v) => Some(
            v.as_str()
                .filter(|s| crate::machines::forms::name_problem(s).is_none())
                .ok_or_else(|| format!("{at}.machines must be an OS or a machine name"))?
                .to_owned(),
        ),
    };
    Ok(Step {
        machines,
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
    let network = match map.get("network") {
        None => None,
        Some(v) => Some(parse_network(v, &format!("{at}.network"))?),
    };
    Ok(SetDef {
        extends,
        budget_seconds,
        steps,
        network,
    })
}

const SECRET_WORDS: &[&str] = &[
    "TOKEN",
    "SECRET",
    "KEY",
    "PASSWORD",
    "PASSWD",
    "COOKIE",
    "AUTH",
    "CREDENTIAL",
];

pub fn secret_env_name(name: &str) -> bool {
    let upper = name.to_ascii_uppercase();
    upper.starts_with("NOTCHLING_") || SECRET_WORDS.iter().any(|w| upper.contains(w))
}

fn valid_env_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 128
        && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
        && !name.starts_with(|c: char| c.is_ascii_digit())
}

pub const REPRO: &str = "repro";
pub const REPRO_FETCH: &str = "repro-fetch";
pub const BOT_CHECK: &str = "bot-check";
pub const RESERVED_SETS: [&str; 3] = [REPRO, REPRO_FETCH, BOT_CHECK];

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
        if RESERVED_SETS.contains(&name.as_str()) {
            return Err(format!(
                "sets.{name} needs another name: Notchling uses {name} for its own runs"
            ));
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
            if let Some(bad) = file.env_pass.iter().find(|n| secret_env_name(n)) {
                return Err(format!(
                    "env.pass can't pass {bad}: secrets come from the Vault, never the environment"
                ));
            }
        }
        if let Some(vault) = env.get("vault") {
            file.vault = strings(vault, "env.vault")?;
        }
    }
    (file.network, file.loopback) = match map.get("network") {
        None => (false, false),
        Some(v) => parse_network(v, "network")?,
    };
    if let Some(writes) = map.get("writes") {
        file.writes = strings(writes, "writes")?;
        if file.writes.len() > 16 {
            return Err("writes takes at most 16 folders".to_string());
        }
        if let Some(bad) = file.writes.iter().find(|w| !writes_ok(w)) {
            return Err(format!(
                "writes takes folders under ~/ or the project, without ..: {bad}"
            ));
        }
    }
    if let Some(ci) = map.get("ci") {
        let names: std::collections::BTreeSet<&str> = sets.keys().map(String::as_str).collect();
        match super::ci::parse(ci, &names, &mut file.unknown) {
            Ok(parsed) => file.ci = parsed,
            Err(problem) => file.ci_error = Some(problem),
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
            if base.extends.is_some()
                && !(name == "nightly"
                    && parent == "full"
                    && base.extends.as_deref() == Some("fast"))
            {
                return Err(format!(
                    "sets.{name} extends {parent}, which extends another set; extends is one level"
                ));
            }
        }
    }
    file.unknown.sort();
    Ok(file)
}

const HOME_DENIED: &[&str] = &[
    ".ssh",
    ".gnupg",
    ".claude",
    ".codex",
    ".gemini",
    ".notchling",
    ".config",
    ".local",
    ".aws",
    ".kube",
    ".docker",
    ".netrc",
    "Library",
    "Applications",
    "Desktop",
    "Documents",
];

pub fn writes_ok(path: &str) -> bool {
    let (home, rel) = match path.strip_prefix("~/") {
        Some(rel) => (true, rel),
        None => (false, path),
    };
    if rel.is_empty() || rel.starts_with('/') || rel.starts_with('~') || rel.contains('\0') {
        return false;
    }
    let parts: Vec<&str> = rel.split('/').collect();
    if parts
        .iter()
        .any(|p| p.is_empty() || *p == "." || *p == ".." || *p == "bin")
    {
        return false;
    }
    if home {
        parts.len() >= 2 && !HOME_DENIED.contains(&parts[0])
    } else {
        !matches!(parts[0], ".git" | ".notchling")
    }
}

fn implied_files(program: &str) -> &'static [&'static str] {
    match base(program) {
        "make" | "gmake" => &["Makefile", "makefile", "GNUmakefile"],
        "npm" | "pnpm" | "yarn" | "bun" => &["package.json"],
        "just" => &["justfile", "Justfile", ".justfile"],
        _ => &[],
    }
}

fn repo_path(arg: &str) -> Option<String> {
    let mut rel = arg;
    while let Some(rest) = rel.strip_prefix("./") {
        rel = rest;
    }
    if rel.is_empty()
        || rel.len() > 1024
        || rel.starts_with('/')
        || rel.starts_with('-')
        || rel.starts_with('~')
        || rel.contains('\0')
        || rel
            .split('/')
            .any(|p| p.is_empty() || p == "." || p == "..")
    {
        return None;
    }
    Some(rel.to_string())
}

pub fn script_args(run: &[String]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut push = |path: Option<String>| {
        if let Some(path) = path {
            if !out.contains(&path) {
                out.push(path);
            }
        }
    };
    for arg in run {
        push(repo_path(arg));
        if let Some((_, value)) = arg.split_once('=') {
            push(repo_path(value));
        }
    }
    if let Ok(i) = real_program(run) {
        if let Some(program) = run.get(i) {
            for name in implied_files(program) {
                push(Some(name.to_string()));
            }
        }
    }
    out
}

pub fn resolve(
    file: &ChecksFile,
    name: &str,
    script: &dyn Fn(&str) -> Probe,
) -> Result<ResolvedSet, String> {
    let def = file
        .sets
        .get(name)
        .ok_or_else(|| format!("no set named {name}"))?;
    let mut steps = Vec::new();
    if let Some(parent) = &def.extends {
        if let Some(base) = file.sets.get(parent) {
            if let Some(first) = base.extends.as_ref().and_then(|first| file.sets.get(first)) {
                steps.extend(first.steps.iter().cloned());
            }
            steps.extend(base.steps.iter().cloned());
        }
    }
    steps.extend(def.steps.iter().cloned());
    if steps.len() > MAX_STEPS {
        return Err(format!("sets.{name} has too many steps"));
    }
    let mut seen = std::collections::BTreeSet::new();
    for step in &steps {
        if !seen.insert(step.id.clone()) {
            return Err(format!("sets.{name} has two steps named {}", step.id));
        }
    }
    let (network, loopback) = def.network.unwrap_or((file.network, file.loopback));
    let mut scripts = BTreeMap::new();
    for step in &steps {
        for path in script_args(&step.run) {
            match script(&path) {
                Probe::Missing | Probe::Folder => {}
                Probe::File(bytes) => {
                    scripts.insert(path, sha256_hex(&bytes));
                }
                Probe::Refused(why) => {
                    return Err(format!(
                        "sets.{name}: step {} names {path}, which {why}",
                        step.id
                    ))
                }
            }
        }
    }
    Ok(ResolvedSet {
        name: name.to_string(),
        budget_seconds: def.budget_seconds.unwrap_or(if name == "nightly" {
            MAX_BUDGET_SECONDS
        } else {
            DEFAULT_BUDGET_SECONDS
        }),
        steps,
        env_pass: file.env_pass.clone(),
        network,
        loopback,
        writes: file.writes.clone(),
        scripts,
        ci: file.ci.of_set(name),
    })
}

pub fn sha256_hex(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    digest.iter().map(|b| format!("{b:02x}")).collect()
}

fn canonical_step(s: &Step) -> Value {
    let mut step = json!({
        "id": s.id,
        "layer": s.layer,
        "run": s.run,
        "timeoutSeconds": s.timeout_seconds,
    });
    if let Some(machine) = &s.machines {
        step["machines"] = json!(machine);
    }
    step
}

pub fn network_value(set: &ResolvedSet) -> Value {
    if set.loopback && !set.network {
        json!(LOOPBACK)
    } else {
        json!(set.network)
    }
}

pub fn canonical(set: &ResolvedSet) -> String {
    let mut value = json!({
        "budgetSeconds": set.budget_seconds,
        "env": set.env_pass,
        "name": set.name,
        "network": network_value(set),
        "scripts": set.scripts,
        "steps": set.steps.iter().map(canonical_step).collect::<Vec<_>>(),
        "version": 1,
        "writes": set.writes,
    });
    if !set.ci.is_empty() {
        value["ci"] = json!(set.ci);
    }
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
    load_from(read_bytes_under(root, CONFIG_PATH, 256 * 1024), &|p| {
        probe_under(root, p, MAX_SCRIPT)
    })
}

pub fn load_from(bytes: Option<Vec<u8>>, script: &dyn Fn(&str) -> Probe) -> Loaded {
    let Some(bytes) = bytes else {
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
    let sets = file
        .sets
        .keys()
        .map(|name| match resolve(&file, name, script) {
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
