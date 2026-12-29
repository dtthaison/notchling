use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use serde_json::{json, Value};

use super::config::{self, sha256_hex, DEFAULT_BUDGET_SECONDS};
use super::files::{DiskFiles, Files, Probe, MAX_READ};
use super::model::{Layer, Stack};
use super::packages;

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
        if let Some((order, layer)) = classify_script(name, body) {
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
    draft_rust(&paths, files, &mut steps, &mut used);
    draft_dart(files, &mut steps, &mut used);
    draft_go(&paths, &mut steps, &mut used);
    draft_python(&paths, files, &mut steps, &mut used);
    draft_swift(&paths, &mut steps, &mut used);

    if steps.is_empty() {
        return Err(NoDraft {
            reason: no_draft_reason(&listing.paths, files, saw_package_json),
        });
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
            "pass": ["PATH"]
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
