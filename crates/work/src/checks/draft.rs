use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::time::SystemTime;

use serde_json::{json, Map, Value};

use super::config::{self, sha256_hex, DEFAULT_BUDGET_SECONDS};
use super::files::{read_bytes_under, DiskFiles, Files, Listing, Probe, MAX_READ};
use super::model::{Layer, Stack};
use super::packages;

pub const UNSAFE_SCRIPT_ARGS: &[&str] = &[
    "--fix", "--write", "-w", "--watch", "watch", "dev", "serve", "--ui", "--update", "-u",
];
pub const MAX_SCRIPT_SHOWN: usize = 240;
const MAX_SCRIPT_DEPTH: usize = 3;
const NPM_TEST_PLACEHOLDER: &str = "Error: no test specified";

#[derive(Debug, Clone, PartialEq, Eq)]
struct StampEntry {
    name: &'static str,
    meta: Option<(u64, Option<SystemTime>)>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RootStamp(Vec<StampEntry>);

struct RootFiles<'a> {
    root: &'a Path,
}

impl Files for RootFiles<'_> {
    fn list(&self) -> Listing {
        let mut paths = Vec::new();
        for name in STACK_FILES {
            if let Ok(meta) = std::fs::symlink_metadata(self.root.join(name)) {
                if !meta.file_type().is_symlink() && meta.is_file() {
                    paths.push((*name).to_string());
                }
            }
        }
        paths.sort();
        Listing { paths, cut: false }
    }

    fn read(&self, path: &str, max: usize) -> Option<String> {
        let buf = read_bytes_under(self.root, path, max.min(MAX_READ))?;
        Some(String::from_utf8_lossy(&buf).into_owned())
    }
}

pub fn root_stamp(root: &Path) -> RootStamp {
    let mut rows = Vec::with_capacity(STACK_FILES.len() + 1);
    let dir_meta = std::fs::symlink_metadata(root)
        .ok()
        .map(|m| (m.len(), m.modified().ok()));
    rows.push(StampEntry {
        name: "",
        meta: dir_meta,
    });
    for name in STACK_FILES {
        let entry = std::fs::symlink_metadata(root.join(name))
            .ok()
            .filter(|m| !m.file_type().is_symlink() && m.is_file())
            .map(|m| (m.len(), m.modified().ok()));
        rows.push(StampEntry { name, meta: entry });
    }
    RootStamp(rows)
}

const STACK_FILES: &[&str] = &[
    "package.json",
    "pnpm-lock.yaml",
    "pnpm-workspace.yaml",
    "yarn.lock",
    "bun.lock",
    "bun.lockb",
    "package-lock.json",
    "Cargo.toml",
    "rustfmt.toml",
    ".rustfmt.toml",
    "pubspec.yaml",
    "analysis_options.yaml",
    "go.mod",
    "go.sum",
    "pyproject.toml",
    "setup.py",
    "setup.cfg",
    "ruff.toml",
    ".ruff.toml",
    "mypy.ini",
    ".mypy.ini",
    "pytest.ini",
    "conftest.py",
    "Package.swift",
    ".swiftlint.yml",
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Draft {
    pub text: String,
    pub sha256: String,
    pub stack_hash: String,
    pub steps: Vec<Vec<String>>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NoDraft {
    pub reason: String,
}

#[derive(Debug, Clone)]
struct DraftStep {
    id: String,
    run: Vec<String>,
    layer: Layer,
}

pub fn draft_dir(root: &Path) -> Result<Draft, NoDraft> {
    draft(&DiskFiles::new(root))
}

pub fn draft_root_dir(root: &Path) -> Result<Draft, NoDraft> {
    draft(&RootFiles { root })
}

pub fn package_script_text(root: &Path, argv: &[String]) -> Option<String> {
    if argv.len() != 3 || argv[1] != "run" {
        return None;
    }
    if !matches!(argv[0].as_str(), "npm" | "pnpm" | "yarn" | "bun") {
        return None;
    }
    let bytes = read_bytes_under(root, "package.json", MAX_READ)?;
    let value = serde_json::from_slice::<Value>(&bytes).ok()?;
    value
        .get("scripts")?
        .get(argv[2].as_str())?
        .as_str()
        .map(str::to_string)
}

pub fn script_preview(raw: &str, max_chars: usize) -> (String, usize) {
    let mut clean = String::new();
    let mut pending_space = false;
    for ch in raw.chars() {
        let is_ws = ch.is_whitespace() || ch.is_control();
        if is_ws {
            if !clean.is_empty() {
                pending_space = true;
            }
        } else {
            if pending_space {
                clean.push(' ');
                pending_space = false;
            }
            clean.push(ch);
        }
    }
    let total = clean.chars().count();
    if total <= max_chars {
        return (clean, 0);
    }
    let mut last_ws: Option<usize> = None;
    let mut cut_at: Option<usize> = None;
    for (count, (idx, ch)) in clean.char_indices().enumerate() {
        if count == max_chars {
            cut_at = Some(idx);
            break;
        }
        if ch.is_whitespace() {
            last_ws = Some(idx);
        }
    }
    let end = match last_ws {
        Some(idx) if idx > 0 => idx,
        _ => cut_at.unwrap_or(clean.len()),
    };
    let head = clean[..end].trim_end().to_string();
    let kept = head.chars().count();
    (head, total.saturating_sub(kept))
}

pub fn stack_hash(files: &dyn Files) -> String {
    let listing = files.list();
    let paths: BTreeSet<&str> = listing.paths.iter().map(String::as_str).collect();
    stack_hash_from(&paths, files)
}

fn stack_hash_from(paths: &BTreeSet<&str>, files: &dyn Files) -> String {
    let mut rows: Vec<(String, String)> = Vec::new();
    for name in STACK_FILES {
        if paths.contains(name) {
            let content = files.read(name, MAX_READ).unwrap_or_default();
            rows.push(((*name).to_string(), sha256_hex(content.as_bytes())));
        }
    }
    let bytes = serde_json::to_vec(&rows).unwrap_or_default();
    sha256_hex(&bytes)
}

pub fn safe_script_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 64
        && !name.starts_with('-')
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b':' | b'_' | b'-' | b'.'))
}

fn step_id(raw: &str, used: &mut BTreeSet<String>) -> String {
    let mut base = String::new();
    for ch in raw.chars() {
        let ch = ch.to_ascii_lowercase();
        if ch.is_ascii_alphanumeric() {
            base.push(ch);
        } else if !base.is_empty() && !base.ends_with('-') {
            base.push('-');
        }
        if base.len() >= 48 {
            break;
        }
    }
    let base = base.trim_matches('-').to_string();
    let base = if base.is_empty() {
        "check".to_string()
    } else {
        base
    };
    if used.insert(base.clone()) {
        return base;
    }
    for n in 2..=999 {
        let candidate = format!("{base}-{n}");
        if used.insert(candidate.clone()) {
            return candidate;
        }
    }
    base
}

fn push_step(
    out: &mut Vec<DraftStep>,
    used: &mut BTreeSet<String>,
    id: &str,
    run: Vec<String>,
    layer: Layer,
) {
    out.push(DraftStep {
        id: step_id(id, used),
        run,
        layer,
    });
}

fn package_manager(paths: &BTreeSet<&str>) -> &'static str {
    if paths.contains("pnpm-lock.yaml") {
        "pnpm"
    } else if paths.contains("yarn.lock") {
        "yarn"
    } else if paths.contains("bun.lock") || paths.contains("bun.lockb") {
        "bun"
    } else {
        "npm"
    }
}

fn split_commands(body: &str) -> Vec<Vec<String>> {
    let mut commands = Vec::new();
    let mut current: Vec<String> = Vec::new();
    let mut token = String::new();
    let mut chars = body.chars().peekable();
    let mut quote: Option<char> = None;
    let flush_token = |token: &mut String, current: &mut Vec<String>| {
        if !token.is_empty() {
            current.push(std::mem::take(token));
        }
    };
    let flush_cmd =
        |token: &mut String, current: &mut Vec<String>, commands: &mut Vec<Vec<String>>| {
            flush_token(token, current);
            if !current.is_empty() {
                commands.push(std::mem::take(current));
            }
        };
    while let Some(ch) = chars.next() {
        if let Some(q) = quote {
            if ch == q {
                quote = None;
            } else if q == '"' && ch == '\\' {
                if let Some(next) = chars.next() {
                    token.push(next);
                }
            } else {
                token.push(ch);
            }
            continue;
        }
        match ch {
            '\'' | '"' => quote = Some(ch),
            '\\' => {
                if let Some(next) = chars.next() {
                    token.push(next);
                }
            }
            ';' | '\n' => flush_cmd(&mut token, &mut current, &mut commands),
            '&' => {
                if chars.peek() == Some(&'&') {
                    chars.next();
                    flush_cmd(&mut token, &mut current, &mut commands);
                } else {
                    flush_cmd(&mut token, &mut current, &mut commands);
                }
            }
            '|' => {
                if chars.peek() == Some(&'|') {
                    chars.next();
                }
                flush_cmd(&mut token, &mut current, &mut commands);
            }
            c if c.is_whitespace() => flush_token(&mut token, &mut current),
            other => token.push(other),
        }
    }
    flush_cmd(&mut token, &mut current, &mut commands);
    commands
}

fn is_unsafe_arg(tok: &str) -> bool {
    UNSAFE_SCRIPT_ARGS.iter().any(|bad| {
        tok == *bad
            || (bad.starts_with("--")
                && tok.starts_with(bad)
                && tok.as_bytes().get(bad.len()) == Some(&b'='))
    })
}

fn skip_env_assignments(tokens: &[String]) -> &[String] {
    let mut at = 0;
    while at < tokens.len() {
        let t = &tokens[at];
        let is_env = t.split_once('=').is_some_and(|(k, _)| {
            !k.is_empty() && k.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
        });
        if is_env {
            at += 1;
        } else {
            break;
        }
    }
    &tokens[at..]
}

fn command_base(tok: &str) -> &str {
    tok.rsplit('/').next().unwrap_or(tok)
}

fn is_vitest_watch(tokens: &[String]) -> bool {
    let rest = skip_env_assignments(tokens);
    let Some(first) = rest.first() else {
        return false;
    };
    let (prog, args) = match command_base(first) {
        "npx" | "bunx" => match rest.get(1) {
            Some(p) => (command_base(p), &rest[2..]),
            None => return false,
        },
        "pnpm" | "yarn" if rest.get(1).map(String::as_str) == Some("exec") => match rest.get(2) {
            Some(p) => (command_base(p), &rest[3..]),
            None => return false,
        },
        other => (other, &rest[1..]),
    };
    if prog != "vitest" {
        return false;
    }
    !args.iter().any(|a| a == "run" || a == "--run")
}

fn called_script(tokens: &[String]) -> Option<Result<&str, ()>> {
    let rest = skip_env_assignments(tokens);
    let first = command_base(rest.first()?);
    let target = match first {
        "npm" | "pnpm" | "yarn" | "bun" if rest.get(1).map(String::as_str) == Some("run") => {
            rest.get(2).map(String::as_str)?
        }
        "pnpm" | "yarn" => {
            let sub = rest.get(1).map(String::as_str)?;
            if sub.starts_with('-') || matches!(sub, "exec" | "dlx") {
                return None;
            }
            sub
        }
        _ => return None,
    };
    if safe_script_name(target) {
        Some(Ok(target))
    } else {
        Some(Err(()))
    }
}

fn script_is_safe(
    name: &str,
    scripts: &Map<String, Value>,
    depth: usize,
    stack: &mut BTreeSet<String>,
) -> bool {
    let Some(body) = scripts.get(name).and_then(Value::as_str) else {
        return false;
    };
    if body.trim().is_empty() || body.contains(NPM_TEST_PLACEHOLDER) {
        return false;
    }
    for tokens in split_commands(body) {
        if tokens.is_empty() {
            continue;
        }
        if tokens.iter().any(|t| is_unsafe_arg(t)) {
            return false;
        }
        if is_vitest_watch(&tokens) {
            return false;
        }
        if let Some(target) = called_script(&tokens) {
            let Ok(target_name) = target else {
                return false;
            };
            if depth >= MAX_SCRIPT_DEPTH {
                return false;
            }
            if !stack.insert(target_name.to_string()) {
                return false;
            }
            let ok = script_is_safe(target_name, scripts, depth + 1, stack);
            stack.remove(target_name);
            if !ok {
                return false;
            }
        }
    }
    true
}

fn classify_script(name: &str, value: &str) -> Option<(u8, Layer)> {
    match name {
        "format:check" | "fmt:check" | "format-check" | "check-format" | "check:format" => {
            Some((0, Layer::Shape))
        }
        "format" | "fmt" if value.contains("--check") || value.contains("--list-different") => {
            Some((0, Layer::Shape))
        }
        "lint" | "lint:check" => Some((1, Layer::Static)),
        "typecheck" | "type-check" | "check:types" | "check-types" | "tsc" => {
            Some((2, Layer::Static))
        }
        "check" => Some((3, Layer::Static)),
        "test" | "test:unit" | "test:ci" => Some((4, Layer::Tests)),
        _ => None,
    }
}

fn draft_js(
    paths: &BTreeSet<&str>,
    files: &dyn Files,
    out: &mut Vec<DraftStep>,
    used: &mut BTreeSet<String>,
) -> bool {
    let Some(text) = files.read("package.json", MAX_READ) else {
        return false;
    };
    let Ok(value) = serde_json::from_str::<Value>(&text) else {
        return false;
    };
    let Some(scripts) = value.get("scripts").and_then(Value::as_object) else {
        return true;
    };
    let pm = package_manager(paths);
    let mut picked: Vec<(u8, String, Layer)> = Vec::new();
    for (name, val) in scripts {
        if !safe_script_name(name) {
            continue;
        }
        let body = val.as_str().unwrap_or_default();
        let Some((order, layer)) = classify_script(name, body) else {
            continue;
        };
        let mut stack = BTreeSet::new();
        stack.insert(name.clone());
        if script_is_safe(name, scripts, 0, &mut stack) {
            picked.push((order, name.clone(), layer));
        }
    }
    picked.sort_by(|a, b| (a.0, &a.1).cmp(&(b.0, &b.1)));
    for (_, name, layer) in picked {
        let run = vec![pm.to_string(), "run".to_string(), name.clone()];
        push_step(out, used, &name, run, layer);
    }
    true
}

fn has_toml_header(text: &str, header: &str) -> bool {
    text.lines().any(|line| line.trim() == header)
}

fn draft_rust(
    paths: &BTreeSet<&str>,
    files: &dyn Files,
    out: &mut Vec<DraftStep>,
    used: &mut BTreeSet<String>,
) {
    let Some(toml) = files.read("Cargo.toml", MAX_READ) else {
        return;
    };
    let is_workspace = has_toml_header(&toml, "[workspace]");
    let is_package = has_toml_header(&toml, "[package]");
    if !is_workspace && !is_package {
        return;
    }
    if paths.contains("rustfmt.toml") || paths.contains(".rustfmt.toml") {
        push_step(
            out,
            used,
            "fmt",
            vec!["cargo".into(), "fmt".into(), "--check".into()],
            Layer::Shape,
        );
    }
    let mut clippy = vec!["cargo".into(), "clippy".into()];
    if is_workspace {
        clippy.push("--workspace".into());
    }
    clippy.push("--all-targets".into());
    push_step(out, used, "clippy", clippy, Layer::Static);

    let mut test = vec!["cargo".into(), "test".into()];
    if is_workspace {
        test.push("--workspace".into());
    }
    push_step(out, used, "test", test, Layer::Tests);
}

fn draft_dart(files: &dyn Files, out: &mut Vec<DraftStep>, used: &mut BTreeSet<String>) {
    let Some(pubspec) = files.read("pubspec.yaml", MAX_READ) else {
        return;
    };
    let is_flutter = pubspec.lines().any(|line| {
        let trimmed = line.trim();
        trimmed == "flutter:" || trimmed == "sdk: flutter"
    });
    let tool = if is_flutter { "flutter" } else { "dart" };
    push_step(
        out,
        used,
        "analyze",
        vec![tool.into(), "analyze".into()],
        Layer::Static,
    );
    push_step(
        out,
        used,
        "test",
        vec![tool.into(), "test".into()],
        Layer::Tests,
    );
}

fn draft_go(paths: &BTreeSet<&str>, out: &mut Vec<DraftStep>, used: &mut BTreeSet<String>) {
    if !paths.contains("go.mod") {
        return;
    }
    push_step(
        out,
        used,
        "vet",
        vec!["go".into(), "vet".into(), "./...".into()],
        Layer::Static,
    );
    push_step(
        out,
        used,
        "test",
        vec!["go".into(), "test".into(), "./...".into()],
        Layer::Tests,
    );
}

fn draft_python(
    paths: &BTreeSet<&str>,
    files: &dyn Files,
    out: &mut Vec<DraftStep>,
    used: &mut BTreeSet<String>,
) {
    let has_marker = paths.contains("pyproject.toml")
        || paths.contains("setup.py")
        || paths.contains("setup.cfg");
    if !has_marker {
        return;
    }
    let pyproject = files.read("pyproject.toml", MAX_READ).unwrap_or_default();
    let has_ruff_format = has_toml_header(&pyproject, "[tool.ruff.format]");
    let has_ruff = has_ruff_format
        || has_toml_header(&pyproject, "[tool.ruff]")
        || paths.contains("ruff.toml")
        || paths.contains(".ruff.toml");
    let has_mypy = has_toml_header(&pyproject, "[tool.mypy]")
        || paths.contains("mypy.ini")
        || paths.contains(".mypy.ini");
    let has_pytest = pyproject.contains("[tool.pytest")
        || pyproject.contains("pytest")
        || paths.contains("pytest.ini")
        || paths.contains("conftest.py");
    if has_ruff_format {
        push_step(
            out,
            used,
            "ruff-format",
            vec!["ruff".into(), "format".into(), "--check".into(), ".".into()],
            Layer::Shape,
        );
    }
    if has_ruff {
        push_step(
            out,
            used,
            "ruff",
            vec!["ruff".into(), "check".into(), ".".into()],
            Layer::Static,
        );
    }
    if has_mypy {
        push_step(
            out,
            used,
            "mypy",
            vec!["mypy".into(), ".".into()],
            Layer::Static,
        );
    }
    if has_pytest {
        push_step(out, used, "pytest", vec!["pytest".into()], Layer::Tests);
    }
}

fn draft_swift(paths: &BTreeSet<&str>, out: &mut Vec<DraftStep>, used: &mut BTreeSet<String>) {
    if !paths.contains("Package.swift") {
        return;
    }
    if paths.contains(".swiftlint.yml") {
        push_step(
            out,
            used,
            "swiftlint",
            vec!["swiftlint".into()],
            Layer::Static,
        );
    }
    push_step(
        out,
        used,
        "test",
        vec!["swift".into(), "test".into()],
        Layer::Tests,
    );
}

fn no_draft_reason(listing: &[String], files: &dyn Files, saw_package_json: bool) -> String {
    let found = packages::find(listing, files);
    if found.iter().any(|p| p.stack == Stack::C) {
        return "No check file was drafted for this C project. Pass one with --file <path>."
            .to_string();
    }
    if saw_package_json {
        return "package.json has no lint, typecheck, format check or test scripts. Pass a check file with --file <path>.".to_string();
    }
    "No supported check commands were found in this folder. Pass a check file with --file <path>."
        .to_string()
}

pub fn draft(files: &dyn Files) -> Result<Draft, NoDraft> {
    let listing = files.list();
    let paths: BTreeSet<&str> = listing.paths.iter().map(String::as_str).collect();
    let mut steps: Vec<DraftStep> = Vec::new();
    let mut used: BTreeSet<String> = BTreeSet::new();

    let saw_package_json = if paths.contains("package.json") {
        draft_js(&paths, files, &mut steps, &mut used)
    } else {
        false
    };
    let before_rust = steps.len();
    draft_rust(&paths, files, &mut steps, &mut used);
    let has_rust = steps.len() > before_rust;
    draft_dart(files, &mut steps, &mut used);
    let before_go = steps.len();
    draft_go(&paths, &mut steps, &mut used);
    let has_go = steps.len() > before_go;
    draft_python(&paths, files, &mut steps, &mut used);
    draft_swift(&paths, &mut steps, &mut used);

    if steps.is_empty() {
        return Err(NoDraft {
            reason: no_draft_reason(&listing.paths, files, saw_package_json),
        });
    }

    let mut env_pass = vec!["PATH", "HOME"];
    if has_rust {
        env_pass.extend(["CARGO_HOME", "RUSTUP_HOME", "RUSTUP_TOOLCHAIN"]);
    }
    if has_go {
        env_pass.extend(["GOPATH", "GOMODCACHE"]);
    }

    let step_values: Vec<Value> = steps
        .iter()
        .map(|s| {
            json!({
                "id": s.id,
                "run": s.run,
                "layer": s.layer.id(),
            })
        })
        .collect();
    let doc = json!({
        "version": 1,
        "sets": {
            "fast": {
                "budgetSeconds": DEFAULT_BUDGET_SECONDS,
                "steps": step_values,
            }
        },
        "network": false,
        "env": {
            "pass": env_pass
        }
    });
    let mut text = serde_json::to_string_pretty(&doc).map_err(|e| NoDraft {
        reason: format!("Could not format the drafted check file: {e}"),
    })?;
    text.push('\n');
    let loaded = config::load_from(Some(text.as_bytes().to_vec()), &|_| Probe::Missing);
    if let Some(err) = loaded.error {
        return Err(NoDraft {
            reason: format!("The drafted check file is not valid: {err}"),
        });
    }
    let sha256 = sha256_hex(text.as_bytes());
    let stack = stack_hash_from(&paths, files);
    let runs = steps.into_iter().map(|s| s.run).collect();
    Ok(Draft {
        text,
        sha256,
        stack_hash: stack,
        steps: runs,
    })
}

pub fn draft_steps(text: &str) -> BTreeMap<String, Vec<Vec<String>>> {
    let loaded = config::load_from(Some(text.as_bytes().to_vec()), &|_| Probe::Missing);
    loaded
        .sets
        .into_iter()
        .filter_map(Result::ok)
        .map(|(set, _)| {
            let runs = set.steps.into_iter().map(|s| s.run).collect();
            (set.name, runs)
        })
        .collect()
}
