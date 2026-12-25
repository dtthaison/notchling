use crate::shell_paths::Walk;
use crate::shell_split::{split, Command};
use crate::shell_wraps::behind_waits;
use crate::tools::paths;
use serde_json::Value;
use std::path::{Path, PathBuf};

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
const SOURCES: &[&str] = &[
    "dependencies",
    "devDependencies",
    "optionalDependencies",
    "peerDependencies",
    "overrides",
    "resolutions",
    "pnpm",
];
const LOCAL: &[&str] = &[
    ".",
    "/",
    "~/",
    "file:",
    "link:",
    "portal:",
    "workspace:",
    "patch:",
];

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

fn fetched(value: &Value) -> bool {
    match value {
        Value::String(source) => !LOCAL.iter().any(|start| source.starts_with(start)),
        Value::Object(map) => map.values().all(fetched),
        _ => true,
    }
}

pub(crate) fn self_contained(manifest: &str) -> bool {
    let Ok(Value::Object(manifest)) = serde_json::from_str(manifest) else {
        return false;
    };
    let quiet = match manifest.get("scripts") {
        None => true,
        Some(Value::Object(scripts)) => SCRIPTS_RUN_BY_INSTALL
            .iter()
            .all(|name| !scripts.contains_key(*name)),
        Some(_) => false,
    };
    quiet
        && !manifest.contains_key("workspaces")
        && SOURCES
            .iter()
            .all(|key| manifest.get(*key).is_none_or(fetched))
}

#[cfg(test)]
#[path = "own_install_tests.rs"]
mod tests;
