use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::time::SystemTime;

use serde_json::{json, Map, Value};

use super::config::{self, sha256_hex, DEFAULT_BUDGET_SECONDS};
use super::files::{read_bytes_under, DiskFiles, Files, Listing, Probe, MAX_READ};
use super::model::{Layer, Stack};
use super::packages;

pub const MAX_SCRIPT_SHOWN: usize = 240;

type CheckTool = (
    &'static str,
    &'static str,
    &'static str,
    &'static str,
    &'static str,
);

const TS_DENIED: &str = "false null -w --watch -b --build --emitDeclarationOnly -d --declaration --declarationMap --sourceMap --outDir --outFile --tsBuildInfoFile --incremental --preserveWatchOutput --init";
const TS_ALLOWED: &str = "-p --project --pretty --noPretty --skipLibCheck --strict --noUnusedLocals --noUnusedParameters --extendedDiagnostics --listFilesOnly --noErrorTruncation --color --noColor";

const CHECK_TOOLS: &[CheckTool] = &[
    ("eslint", "", "", "--fix --fix-type -o --output-file", "--max-warnings --ext --quiet --format -f --config -c --ignore-path --ignore-pattern --no-ignore --no-eslintrc --no-inline-config --no-error-on-unmatched-pattern --fix-dry-run --report-unused-disable-directives --report-unused-disable-directives-severity --color --no-color"),
    ("oxlint", "", "", "--fix --fix-suggestions --fix-dangerously --watch -w", "--quiet --deny-warnings --max-warnings --format -f --config -c --ignore-path --ignore-pattern --no-ignore --tsconfig --deny -D --warn -W --allow -A --threads --silent"),
    ("stylelint", "", "", "--fix -o --output-file", "--quiet -q --formatter -f --config --ignore-path --ignore-pattern --disable-default-ignores --allow-empty-input --max-warnings --color --no-color --report-needless-disables --report-invalid-scope-disables --report-descriptionless-disables"),
    ("tsc", "", "--noEmit", TS_DENIED, TS_ALLOWED),
    ("vue-tsc", "", "--noEmit", TS_DENIED, TS_ALLOWED),
    ("svelte-check", "", "", "--watch -w --preserveWatchOutput", "--tsconfig --workspace --threshold --fail-on-warnings --output --compiler-warnings --diagnostic-sources --ignore --no-tsconfig"),
    ("astro", "check", "", "--watch -w", "--root --tsconfig --minimumFailingSeverity --minimumSeverity --verbose --silent"),
    ("next", "lint", "", "--fix -o --output-file", "--dir --file --strict --max-warnings --quiet --format"),
    ("biome", "check lint ci", "", "--write --apply --apply-unsafe --fix --unsafe", "--no-errors-on-unmatched --error-on-warnings --reporter --max-diagnostics --verbose --colors --config-path --diagnostic-level --files-ignore-unknown --log-level --log-kind --skip-errors --staged --changed --since"),
    ("prettier", "", "--check -c --list-different -l", "--write -w", "--config --ignore-path --no-editorconfig --no-color --color --log-level --ignore-unknown --no-error-on-unmatched-pattern --with-node-modules"),
    ("vitest", "run?", "", "watch dev serve ui init html blob --reporter=html --reporter=blob --watch -w --ui --update -u --open --api", "--run --passWithNoTests --reporter --config -c --project --root --dir --environment --pool --maxWorkers --minWorkers --maxThreads --minThreads --bail --silent --no-color --color --typecheck --globals --testTimeout --hookTimeout --retry --exclude --shard --changed"),
    ("jest", "", "", "watch dev serve --watch -w --watchAll --update --updateSnapshot -u --init --clearCache --outputFile", "--ci --runInBand -i --passWithNoTests --config -c --projects --selectProjects --testPathPattern --testPathIgnorePatterns --testNamePattern -t --maxWorkers --bail -b --silent --verbose --colors --no-colors --no-cache --detectOpenHandles --forceExit --testTimeout --reporters --shard --onlyChanged -o --changedSince --rootDir"),
    ("mocha", "", "", "init --watch -w --watch-files --watch-ignore", "--spec --require -r --extension --file --ignore --exclude --grep -g --fgrep -f --invert -i --bail -b --exit --reporter -R --timeout -t --slow -s --parallel --jobs -j --recursive --color --no-color --forbid-only --forbid-pending --config --no-config --no-package --check-leaks --pass-with-no-tests --retries"),
    ("ava", "", "", "debug --watch -w --update-snapshots -u --reset-cache", "--verbose -v --tap -t --fail-fast --match -m --timeout -T --concurrency -c --serial -s --config --color --no-color --no-worker-threads --fail-without-assertions"),
    ("node", "--test", "", "--watch --watch-path --watch-preserve-output --test-update-snapshots -e --eval -p --print -c --check -i --interactive", "--test-name-pattern --test-skip-pattern --test-only --test-concurrency --test-reporter --test-timeout --test-shard --experimental-strip-types --no-warnings --enable-source-maps"),
    ("bun", "test", "", "--watch -w --update-snapshots -u", "--timeout --bail --concurrent --max-concurrency --only --test-name-pattern -t --rerun-each --todo --pass-with-no-tests --randomize --seed --dots --only-failures --reporter"),
];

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

pub struct PackageScripts {
    pub pm: String,
    pub root: String,
    pub entries: Vec<(String, String)>,
    pub not_all_shown: bool,
}

pub fn package_scripts(root: &Path, argv: &[String]) -> Option<PackageScripts> {
    let Some((pm, name, has_extra_args)) = script_name_of(argv) else {
        let pm = unfollowed_pm_call(argv)?;
        return Some(PackageScripts {
            pm: pm.to_string(),
            root: String::new(),
            entries: Vec::new(),
            not_all_shown: true,
        });
    };
    let unshown = || {
        Some(PackageScripts {
            pm: pm.to_string(),
            root: name.to_string(),
            entries: Vec::new(),
            not_all_shown: true,
        })
    };
    let Some(bytes) = read_bytes_under(root, "package.json", MAX_READ) else {
        return unshown();
    };
    let Ok(value) = serde_json::from_slice::<Value>(&bytes) else {
        return unshown();
    };
    let Some(scripts) = value.get("scripts").and_then(Value::as_object) else {
        return unshown();
    };
    let Some(body) = scripts.get(name).and_then(Value::as_str) else {
        return unshown();
    };
    let mut entries = Vec::new();
    let mut not_all_shown = has_extra_args || !safe_script_name(name);
    for (hook, is_root) in [
        (format!("pre{name}"), false),
        (name.to_string(), true),
        (format!("post{name}"), false),
    ] {
        let raw = if is_root {
            body
        } else {
            match scripts.get(&hook) {
                None => continue,
                Some(v) => match v.as_str() {
                    Some(s) => s,
                    None => {
                        not_all_shown = true;
                        continue;
                    }
                },
            }
        };
        if !is_known_script_body(raw) {
            not_all_shown = true;
        }
        entries.push((hook, raw.to_string()));
    }
    Some(PackageScripts {
        pm: pm.to_string(),
        root: name.to_string(),
        entries,
        not_all_shown,
    })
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

fn has_word(list: &str, word: &str) -> bool {
    list.split_whitespace().any(|w| w == word)
}

fn matches_flag(arg: &str, list: &str) -> bool {
    list.split_whitespace().any(|flag| {
        arg == flag
            || (flag.starts_with("--")
                && arg.starts_with(flag)
                && arg.as_bytes().get(flag.len()) == Some(&b'='))
    })
}

fn is_known_command(part: &str) -> bool {
    let tokens: Vec<&str> = part.split([' ', '\t']).filter(|t| !t.is_empty()).collect();
    let Some((&program, mut args)) = tokens.split_first() else {
        return false;
    };
    if program.contains('=') {
        return false;
    }
    let Some(&(_, subcommands, required_any, denied, allowed)) =
        CHECK_TOOLS.iter().find(|t| t.0 == program)
    else {
        return false;
    };
    if !subcommands.is_empty() {
        let optional = subcommands.ends_with('?');
        let list = subcommands.trim_end_matches('?');
        match args.first().copied() {
            Some(sub) if has_word(list, sub) => args = &args[1..],
            _ if optional => {}
            _ => return false,
        }
    }
    if args.iter().any(|arg| matches_flag(arg, denied)) {
        return false;
    }
    if !required_any.is_empty() && !args.iter().any(|arg| has_word(required_any, arg)) {
        return false;
    }
    args.iter()
        .filter(|arg| arg.starts_with('-'))
        .all(|arg| has_word(required_any, arg) || matches_flag(arg, allowed))
}

fn is_known_script_body(body: &str) -> bool {
    if body.trim().is_empty() {
        return false;
    }
    if body.chars().any(|c| {
        c.is_control()
            || matches!(
                c,
                '\'' | '"' | '|' | '>' | '<' | ';' | '$' | '`' | '(' | ')' | '\\' | '#'
            )
    }) {
        return false;
    }
    body.split("&&")
        .all(|part| !part.contains('&') && is_known_command(part))
}

fn is_known_script(name: &str, scripts: &Map<String, Value>) -> bool {
    let Some(body) = scripts.get(name).and_then(Value::as_str) else {
        return false;
    };
    if !is_known_script_body(body) {
        return false;
    }
    for prefix in ["pre", "post"] {
        let hook = format!("{prefix}{name}");
        if let Some(val) = scripts.get(&hook) {
            if !val.as_str().is_some_and(is_known_script_body) {
                return false;
            }
        }
    }
    true
}

fn pm_name(tok: &str) -> Option<&'static str> {
    match tok.rsplit('/').next().unwrap_or(tok) {
        "npm" => Some("npm"),
        "pnpm" => Some("pnpm"),
        "yarn" => Some("yarn"),
        "bun" => Some("bun"),
        _ => None,
    }
}

fn is_exempt_pm_call(tokens: &[String]) -> bool {
    let Some(pm) = tokens.first().and_then(|t| pm_name(t)) else {
        return false;
    };
    let sub = tokens.get(1).map(String::as_str);
    if matches!(sub, Some("exec" | "dlx")) {
        return is_known_command(&tokens[2..].join(" "));
    }
    pm == "bun" && sub == Some("test")
}

fn unfollowed_pm_call(tokens: &[String]) -> Option<&'static str> {
    if is_exempt_pm_call(tokens) {
        return None;
    }
    let has = |word: &str| tokens.iter().any(|tok| tok == word);
    if ["run-s", "run-p", "npm-run-all"].iter().any(|w| has(w)) || (has("node") && has("--run")) {
        return Some("npm");
    }
    for tok in tokens {
        if let Some(pm) = pm_name(tok) {
            return Some(pm);
        }
        for prefix in ["npm:", "pnpm:", "yarn:", "bun:"] {
            if tok.starts_with(prefix) {
                return Some(prefix.trim_end_matches(':'));
            }
        }
    }
    None
}

fn script_name_of(tokens: &[String]) -> Option<(&'static str, &str, bool)> {
    let pm = pm_name(tokens.first()?)?;
    let sub = tokens.get(1).map(String::as_str)?;
    if matches!(sub, "run" | "run-script") {
        let name = tokens.get(2).map(String::as_str)?;
        return Some((pm, name, tokens.len() > 3));
    }
    if pm != "bun" && matches!(sub, "test" | "start" | "stop" | "restart") {
        return Some((pm, sub, tokens.len() > 2));
    }
    if pm == "npm" && matches!(sub, "t" | "tst") {
        return Some((pm, "test", tokens.len() > 2));
    }
    if matches!(pm, "pnpm" | "yarn") && !sub.starts_with('-') && !matches!(sub, "exec" | "dlx") {
        return Some((pm, sub, tokens.len() > 2));
    }
    None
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
        if is_known_script(name, scripts) {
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

fn no_draft_reason(listing: &[String], files: &dyn Files, saw_package_json: bool) -> String {
    let found = packages::find(listing, files);
    if found
        .iter()
        .any(|p| matches!(p.stack, Stack::Dart | Stack::Swift))
    {
        return "No check file was drafted for this Dart, Flutter or Swift project because their tools need to write outside the project. Pass one with --file <path>."
            .to_string();
    }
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
    let before_go = steps.len();
    draft_go(&paths, &mut steps, &mut used);
    let has_go = steps.len() > before_go;
    draft_python(&paths, files, &mut steps, &mut used);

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
