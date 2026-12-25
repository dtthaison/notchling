use crate::shell_paths::Walk;
use crate::shell_split::{split, Command};
use crate::shell_wraps::behind_waits;
use crate::tools::paths;
use regex::Regex;
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::sync::LazyLock;

const SWITCHES: &[&str] = &[
    "--frozen-lockfile",
    "--immutable",
    "--no-save",
    "--production",
    "--prod",
    "--ignore-scripts",
    "--no-audit",
    "--no-fund",
    "--legacy-peer-deps",
    "--prefer-offline",
    "--offline",
    "--silent",
    "--quiet",
    "--verbose",
    "--no-progress",
    "--no-optional",
    "--omit=dev",
    "--include=dev",
];
const HARMLESS_ENV: &[&str] = &["CI=1", "CI=true"];
const SCRIPTS_RUN_BY_INSTALL: &[&str] = &[
    "preinstall",
    "install",
    "postinstall",
    "preprepare",
    "prepare",
    "postprepare",
    "prepublish",
    "dependencies",
    "pnpm:devPreinstall",
];
const DEPENDENCIES: &[&str] = &[
    "dependencies",
    "devDependencies",
    "optionalDependencies",
    "peerDependencies",
];
const OVERRIDES: &[&str] = &["overrides", "resolutions"];
const ORDINARY: &[&str] = &[
    "$schema",
    "activationEvents",
    "author",
    "ava",
    "babel",
    "browser",
    "browserslist",
    "bugs",
    "bundleDependencies",
    "bundledDependencies",
    "bin",
    "c8",
    "categories",
    "commitlint",
    "config",
    "contributes",
    "contributors",
    "cpu",
    "description",
    "directories",
    "displayName",
    "engines",
    "eslintConfig",
    "exports",
    "files",
    "funding",
    "homepage",
    "husky",
    "icon",
    "imports",
    "jest",
    "jsdelivr",
    "keywords",
    "libc",
    "license",
    "licenses",
    "lint-staged",
    "main",
    "maintainers",
    "man",
    "mocha",
    "module",
    "name",
    "nyc",
    "os",
    "peerDependenciesMeta",
    "postcss",
    "prettier",
    "private",
    "publishConfig",
    "publisher",
    "release",
    "repository",
    "sideEffects",
    "size-limit",
    "source",
    "style",
    "stylelint",
    "type",
    "typeScriptVersion",
    "types",
    "typesVersions",
    "typings",
    "unpkg",
    "version",
];
const ARCHIVES: &[&str] = &[".tgz", ".tar.gz", ".tar"];
const REGISTRIES: &[&str] = &[
    "https://registry.npmjs.org/",
    "https://registry.yarnpkg.com/",
];

fn pattern(text: &str) -> Regex {
    Regex::new(text).unwrap_or_else(|e| unreachable!("{e}"))
}

static VERSION: LazyLock<Regex> = LazyLock::new(|| {
    pattern(
        r"^(?:\^|~>?|[<>]=?|=)?(?:v?(?:\d+|[xX*])(?:\.(?:\d+|[xX*])){0,2}(?:-[0-9A-Za-z.-]+)?(?:\+[0-9A-Za-z.-]+)?)?$",
    )
});
static TAG: LazyLock<Regex> = LazyLock::new(|| pattern(r"^[A-Za-z][A-Za-z0-9._-]*$"));
static NAME: LazyLock<Regex> = LazyLock::new(|| {
    pattern(r"^(?:@[A-Za-z0-9~-][A-Za-z0-9._~-]*/)?[A-Za-z0-9~-][A-Za-z0-9._~-]*$")
});
static MANAGER: LazyLock<Regex> = LazyLock::new(|| {
    pattern(
        r"^(?:npm|pnpm|yarn|bun)@\d+(?:\.\d+){0,2}(?:-[0-9A-Za-z.-]+)?(?:\+[A-Za-z0-9.=+/_-]+)?$",
    )
});
static ADDRESSED: LazyLock<Regex> =
    LazyLock::new(|| pattern(r#"(?i)(?:[a-z][a-z0-9+.-]*://|https?:)[^\s"'`,)}\]]*"#));
static PINNED: LazyLock<Regex> =
    LazyLock::new(|| pattern(r#"(?:\bresolved[ \t]+|\btarball[ \t]*:[ \t]*)["']?([^\s"',}]*)"#));
static RESOLUTION: LazyLock<Regex> =
    LazyLock::new(|| pattern(r"(?m)^[ \t]*resolution:[ \t]*([^\s{][^\n]*)$"));
static ELSEWHERE: LazyLock<Regex> = LazyLock::new(|| {
    pattern(
        r#"(?i)(?:^|[^a-z0-9_-])(?:file|link|portal|patch|exec|github|gitlab|bitbucket|gist|git|git\+[a-z]+|ssh|directory|repo|commit)[ \t]*:|type[ \t]*:[ \t]*(?:git|directory)|git@|patchedDependencies|workspace:(?:[^.]|\.[^"':\s])"#,
    )
});
static TRAILING: LazyLock<Regex> = LazyLock::new(|| pattern(r",(\s*[}\]])"));
pub(crate) const SETTINGS: &[&str] = &[
    ".npmrc",
    ".yarnrc",
    ".yarnrc.yml",
    ".pnpmfile.cjs",
    ".pnpmfile.js",
    ".pnpmfile.mjs",
    "bunfig.toml",
    "binding.gyp",
];
pub(crate) const LOCKS: &[&str] = &[
    "bun.lock",
    "bun.lockb",
    "package-lock.json",
    "npm-shrinkwrap.json",
    "pnpm-lock.yaml",
    "yarn.lock",
];
pub(crate) const WORKSPACE: &str = "pnpm-workspace.yaml";

fn installs(cmd: &Command) -> bool {
    let Some((head, args)) = cmd.words.split_first() else {
        return false;
    };
    let first = args.first().map(String::as_str);
    let switches = match (head.as_str(), first) {
        ("bun" | "npm" | "pnpm" | "yarn", Some("install")) | ("npm", Some("ci")) => &args[1..],
        ("yarn", _) => args,
        _ => return false,
    };
    switches.iter().all(|arg| SWITCHES.contains(&arg.as_str()))
}

fn changes_folder(cmd: &Command) -> bool {
    matches!(&cmd.words[..], [cd, to] if cd == "cd" && !to.starts_with('-') && !to.contains('$'))
}

fn trims(cmd: &Command) -> bool {
    let Some((head, args)) = cmd.words.split_first() else {
        return false;
    };
    let count = |arg: &String| arg == "-n" || arg.trim_start_matches('-').parse::<u32>().is_ok();
    matches!(head.as_str(), "tail" | "head") && cmd.env.is_empty() && args.iter().all(count)
}

fn trimmed(after: &str) -> bool {
    let parsed = split(after);
    !after.contains(['&', '|', ';', '\n'])
        && parsed.plain
        && matches!(&parsed.commands[..], [only] if trims(only))
}

pub(crate) fn manifest(command: &str, folder: Option<&Path>) -> Option<PathBuf> {
    if command.contains(['<', '>']) {
        return None;
    }
    let (line, after) = match command.split_once('|') {
        Some((line, after)) => (line, Some(after)),
        None => (command, None),
    };
    if after.is_some_and(|after| !trimmed(after)) || line.replace("&&", ";").contains('&') {
        return None;
    }
    let parsed = split(line);
    if !parsed.plain {
        return None;
    }
    let mut walk = Walk::new(folder);
    let mut found: Option<PathBuf> = None;
    for raw in &parsed.commands {
        let whole = walk.expand(raw);
        let cmd = behind_waits(&whole);
        let harmless = |set: &String| HARMLESS_ENV.contains(&set.as_str());
        if !cmd.env.iter().all(harmless) {
            return None;
        }
        if installs(&cmd) {
            let here = paths::taken(&walk.dir()?.join("package.json"));
            if found.replace(here.clone()).is_some_and(|was| was != here) {
                return None;
            }
        } else if !changes_folder(&whole) {
            return None;
        }
        if !walk.step(&whole) {
            return None;
        }
    }
    found
}

fn versioned(spec: &str) -> bool {
    let lower = spec.to_ascii_lowercase();
    let range = |part: &str| {
        part.split_whitespace()
            .all(|word| word == "-" || VERSION.is_match(word))
    };
    !ARCHIVES.iter().any(|end| lower.ends_with(end))
        && (TAG.is_match(spec) || spec.split("||").all(range))
}

fn remote(spec: &str) -> bool {
    let Some(alias) = spec.strip_prefix("npm:") else {
        return versioned(spec);
    };
    let at = alias.rfind('@').filter(|at| *at > 0);
    let (name, range) = at.map_or((alias, ""), |at| (&alias[..at], &alias[at + 1..]));
    NAME.is_match(name) && versioned(range)
}

fn sources(value: &Value, nested: bool) -> bool {
    let source = |value: &Value| match value {
        Value::String(spec) => remote(spec),
        _ => nested && sources(value, nested),
    };
    value
        .as_object()
        .is_some_and(|map| map.values().all(source))
}

pub(crate) fn self_contained(manifest: &str) -> bool {
    let Ok(Value::Object(manifest)) = serde_json::from_str(manifest) else {
        return false;
    };
    manifest.iter().all(|(key, value)| match key.as_str() {
        "scripts" => value.as_object().is_some_and(|scripts| {
            SCRIPTS_RUN_BY_INSTALL
                .iter()
                .all(|name| !scripts.contains_key(*name))
        }),
        "packageManager" => value.as_str().is_some_and(|name| MANAGER.is_match(name)),
        key if DEPENDENCIES.contains(&key) => sources(value, false),
        key if OVERRIDES.contains(&key) => sources(value, true),
        key => ORDINARY.contains(&key),
    })
}

fn registry(address: &str) -> bool {
    REGISTRIES.iter().any(|start| address.starts_with(start))
}

fn locked(entry: &Value) -> bool {
    let spec = |value: &Value| match value {
        Value::String(spec) => remote(spec) || registry(spec),
        Value::Object(_) => locked(value),
        _ => false,
    };
    entry.as_object().is_some_and(|fields| {
        fields.iter().all(|(field, value)| match field.as_str() {
            "resolved" => value.as_str().is_some_and(registry),
            "version" | "from" => value.is_string() && spec(value),
            "link" => value.as_bool() == Some(false),
            "requires" if value.is_boolean() => true,
            "requires"
            | "dependencies"
            | "devDependencies"
            | "optionalDependencies"
            | "peerDependencies" => value.as_object().is_some_and(|map| map.values().all(spec)),
            _ => true,
        })
    })
}

fn installed(path: &str) -> bool {
    path.is_empty()
        || path.starts_with("node_modules/") && !path.split('/').any(|part| part == "..")
}

fn json_lock(text: &str) -> bool {
    let Ok(lock) = serde_json::from_str::<Value>(text) else {
        return false;
    };
    let packages = |packages: &Value| {
        packages.as_object().is_some_and(|packages| {
            packages
                .iter()
                .all(|(path, package)| installed(path) && locked(package))
        })
    };
    locked(&lock) && lock.get("packages").is_none_or(packages)
}

fn bun_package(entry: &Value) -> bool {
    let id = entry.get(0).and_then(Value::as_str);
    let Some((name, spec)) = id.and_then(|id| id.rsplit_once('@')) else {
        return false;
    };
    let from = entry.get(1).and_then(Value::as_str);
    NAME.is_match(name)
        && versioned(spec)
        && from.is_none_or(|from| from.is_empty() || registry(from))
}

fn bun_lock(text: &str) -> bool {
    let tidy = TRAILING.replace_all(text, "$1");
    let Ok(Value::Object(lock)) = serde_json::from_str(&tidy) else {
        return false;
    };
    lock.get("packages").is_none_or(|packages| {
        packages
            .as_object()
            .is_some_and(|packages| packages.values().all(bun_package))
    })
}

fn text_lock(text: &str) -> bool {
    let berry = |found: &str| {
        let found = found.trim().trim_matches('"');
        found.contains("@npm:") || found.ends_with("@workspace:.")
    };
    !text.contains('\\')
        && !ELSEWHERE.is_match(text)
        && ADDRESSED
            .find_iter(text)
            .all(|found| registry(found.as_str()))
        && PINNED.captures_iter(text).all(|found| registry(&found[1]))
        && RESOLUTION.captures_iter(text).all(|found| berry(&found[1]))
}

pub(crate) fn registry_only(name: &str, text: &str) -> bool {
    match name {
        "package-lock.json" | "npm-shrinkwrap.json" => json_lock(text),
        "bun.lock" => bun_lock(text) && text_lock(text),
        "yarn.lock" | "pnpm-lock.yaml" => text_lock(text),
        _ => false,
    }
}

#[cfg(test)]
#[path = "own_install_tests.rs"]
mod tests;
