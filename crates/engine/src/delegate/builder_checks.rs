use super::options::{command_ok, MAX_COMMANDS};
use crate::checks::config::{self, Loaded, ResolvedSet};
use std::path::Path;

pub const FAST_SET: &str = "fast";
pub const FULL_SET: &str = "full";
pub const WINDOWS_STEP: &str = "windows";
const WINDOWS_SCRIPT: &str = "check-windows.sh";
pub const GIT_COMMANDS: [&str; 2] = ["git status", "git diff"];

const RUNNERS: [&str; 4] = ["npm", "yarn", "pnpm", "bun"];
const RUNNER_RUNS: [&str; 5] = ["run", "run-script", "exec", "x", "dlx"];
const RUNNER_WIDE: [&str; 2] = ["workspace", "workspaces"];
const COMPOSE_WIDE: [&str; 2] = ["run", "exec"];

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Defaults {
    pub commands: Vec<String>,
    pub fast: Vec<String>,
    pub from: Option<&'static str>,
}

fn is_flag(word: &str) -> bool {
    word.starts_with('-') || word.starts_with('+')
}

fn prefix_end(run: &[String], program: usize) -> Option<usize> {
    let name = run[program].rsplit('/').next().unwrap_or(&run[program]);
    let word = |i: usize| run.get(i).map(String::as_str).filter(|w| !is_flag(w));
    let sub = program + 1;
    if run.get(sub).is_none() {
        return Some(program);
    }
    let first = word(sub)?;
    if RUNNERS.contains(&name) {
        if RUNNER_WIDE.contains(&first) {
            return None;
        }
        if RUNNER_RUNS.contains(&first) {
            return word(sub + 1).map(|_| sub + 1);
        }
        return Some(sub);
    }
    if name == "docker" {
        if first != "compose" {
            return None;
        }
        let inner = word(sub + 1)?;
        return (!COMPOSE_WIDE.contains(&inner)).then_some(sub + 1);
    }
    Some(sub)
}

pub fn prefix(run: &[String]) -> Option<String> {
    if config::is_shell_string(run).unwrap_or(true) {
        return None;
    }
    let program = config::real_program(run).ok()?;
    run.get(program)?;
    let end = prefix_end(run, program).unwrap_or(run.len() - 1);
    let words = &run[..=end];
    if words
        .iter()
        .any(|w| w.is_empty() || w.contains(char::is_whitespace))
    {
        return None;
    }
    Some(words.join(" ")).filter(|c| command_ok(c))
}

fn set<'a>(loaded: &'a Loaded, name: &str) -> Option<&'a ResolvedSet> {
    loaded.sets.iter().find_map(|s| match s {
        Ok((set, _)) if set.name == name => Some(set),
        _ => None,
    })
}

pub fn from_loaded(loaded: &Loaded) -> Defaults {
    let mut commands: Vec<String> = Vec::new();
    for name in [FAST_SET, FULL_SET] {
        for step in set(loaded, name).map_or(&[][..], |s| s.steps.as_slice()) {
            if let Some(command) = prefix(&step.run).filter(|c| !commands.contains(c)) {
                commands.push(command);
            }
        }
    }
    commands.truncate(MAX_COMMANDS - GIT_COMMANDS.len());
    for git in GIT_COMMANDS {
        if !commands.iter().any(|c| c == git) {
            commands.push(git.to_string());
        }
    }
    let windows = set(loaded, FULL_SET)
        .map_or(&[][..], |s| s.steps.as_slice())
        .iter()
        .filter(|step| step.id == WINDOWS_STEP);
    let fast = set(loaded, FAST_SET)
        .map_or(&[][..], |s| s.steps.as_slice())
        .iter()
        .chain(windows)
        .filter(|step| prefix(&step.run).is_some())
        .map(|step| {
            let line = step.run.join(" ");
            if step.id == WINDOWS_STEP && !step.run.iter().any(|word| word == "--changed") {
                format!("{line} --changed")
            } else {
                line
            }
        })
        .fold(Vec::new(), |mut lines: Vec<String>, line| {
            if !lines.contains(&line) {
                lines.push(line);
            }
            lines
        });
    let from = loaded.file.as_ref().map(|_| config::CONFIG_PATH);
    Defaults {
        commands,
        fast,
        from,
    }
}

pub fn defaults(folder: &Path) -> Defaults {
    if crate::checks::repo::main_root(folder).is_none() {
        return Defaults::default();
    }
    from_loaded(&config::load(folder))
}

pub fn source_of(folder: &Path, commands: &[String]) -> Option<&'static str> {
    if commands.is_empty() {
        return None;
    }
    let d = defaults(folder);
    d.from.filter(|_| d.commands == commands)
}

pub fn fast_of(folder: &Path, commands: &[String]) -> Vec<String> {
    if commands.is_empty() {
        return Vec::new();
    }
    defaults(folder)
        .fast
        .into_iter()
        .filter(|line| commands.iter().any(|c| starts_with_words(line, c)))
        .collect()
}

pub fn starts_with_words(line: &str, prefix: &str) -> bool {
    let mut words = line.split_whitespace();
    prefix
        .split_whitespace()
        .all(|p| words.next().is_some_and(|w| w == p))
}

fn checks_windows(line: &str) -> bool {
    line.split_whitespace()
        .any(|word| word.rsplit('/').next() == Some(WINDOWS_SCRIPT))
}

pub fn note(fast: &[String]) -> String {
    let rules = crate::words::delegate::builder_command_rules();
    if fast.is_empty() {
        return rules.to_string();
    }
    let windows = if fast.iter().any(|line| checks_windows(line)) {
        format!(" {}", crate::words::delegate::builder_windows())
    } else {
        String::new()
    };
    format!(
        "{}{windows} {rules}",
        crate::words::delegate::builder_run_checks(&fast.join("; "))
    )
}

#[cfg(test)]
#[path = "builder_checks_tests.rs"]
mod tests;
