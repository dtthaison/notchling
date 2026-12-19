use std::path::{Component, Path};

const LEAVING: [&str; 3] = ["--output", "--no-index", "--manifest-path"];
const GIT_LEAVING: [&str; 2] = ["output", "no-index"];
const TARGET_DIR: &str = "--target-dir";
const OWN_TARGET: &str = "target";
const ENV: &str = "env ";

pub const CLAUDE_DENIED: [&str; 17] = [
    "Bash(* --output*)",
    "Bash(* --no-index*)",
    "Bash(* --manifest-path*)",
    "Bash(git * --ou*)",
    "Bash(git * --no-i*)",
    "Bash(git * -o*)",
    "Bash(* --target-dir /*)",
    "Bash(* --target-dir=/*)",
    "Bash(* --target-dir ~*)",
    "Bash(* --target-dir=~*)",
    "Bash(* /*)",
    "Bash(*=/*)",
    "Bash(* ~*)",
    "Bash(* ..)",
    "Bash(* ../*)",
    "Bash(*/..*)",
    "Bash(*=..*)",
];

fn escapes(path: &str, folder: &Path) -> bool {
    if path.starts_with('~') {
        return true;
    }
    let path = Path::new(path);
    if path.components().any(|c| c == Component::ParentDir) {
        return true;
    }
    (path.is_absolute() || path.has_root()) && !(folder.has_root() && path.starts_with(folder))
}

fn option_leaves(name: &str, git: bool) -> bool {
    if LEAVING.contains(&name) {
        return true;
    }
    if !git {
        return false;
    }
    match name.strip_prefix("--") {
        Some(long) => long.len() >= 2 && GIT_LEAVING.iter().any(|l| l.starts_with(long)),
        None => name.contains('o'),
    }
}

pub fn stays_inside(words: &[String], folder: &Path) -> bool {
    let Some((program, args)) = words.split_first() else {
        return true;
    };
    let git = program.rsplit('/').next() == Some("git");
    let mut wants_target = false;
    for word in args {
        if wants_target {
            if word != OWN_TARGET {
                return false;
            }
            wants_target = false;
            continue;
        }
        let (name, value) = match word.split_once('=') {
            Some((name, value)) => (name, Some(value)),
            None => (word.as_str(), None),
        };
        if name.starts_with('-') && name.len() > 1 {
            if option_leaves(name, git) {
                return false;
            }
            if name == TARGET_DIR {
                match value {
                    Some(v) if v != OWN_TARGET => return false,
                    Some(_) => {}
                    None => wants_target = true,
                }
                continue;
            }
        }
        if escapes(word, folder) || value.is_some_and(|v| escapes(v, folder)) {
            return false;
        }
    }
    !wants_target
}

fn plain_name(name: &str) -> bool {
    let mut chars = name.chars();
    chars
        .next()
        .is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
        && chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
}

fn plain_value(value: &str) -> bool {
    !value.is_empty()
        && value
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "-_./,@+%".contains(c))
        && !value.starts_with('/')
        && !Path::new(value)
            .components()
            .any(|c| c == Component::ParentDir)
}

pub fn env_rest(command: &str) -> Option<&str> {
    let Some(mut rest) = command.strip_prefix(ENV) else {
        return (command.trim() != ENV.trim()).then_some(command);
    };
    let mut assigned = false;
    loop {
        rest = rest.trim_start_matches(' ');
        let (word, after) = rest.split_once(' ').unwrap_or((rest, ""));
        let Some((name, value)) = word.split_once('=') else {
            break;
        };
        if !plain_name(name) || !plain_value(value) {
            return None;
        }
        assigned = true;
        rest = after;
    }
    (assigned && !rest.is_empty()).then_some(rest)
}

#[cfg(test)]
#[path = "command_scope_tests.rs"]
mod tests;
