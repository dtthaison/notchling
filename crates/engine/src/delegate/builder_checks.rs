use super::options::{command_ok, MAX_COMMANDS};
use crate::checks::config::{self, Loaded, ResolvedSet};
use std::path::Path;

pub const FAST_SET: &str = "fast";
pub const FULL_SET: &str = "full";
pub const GIT_COMMANDS: [&str; 2] = ["git status", "git diff"];

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Defaults {
    pub commands: Vec<String>,
    pub fast: Vec<String>,
}

pub fn prefix(run: &[String]) -> Option<String> {
    if config::is_shell_string(run).unwrap_or(true) {
        return None;
    }
    let program = config::real_program(run).ok()?;
    run.get(program)?;
    let end = run
        .iter()
        .enumerate()
        .skip(program + 1)
        .find(|(_, word)| !word.starts_with('-'))
        .map_or(program, |(i, _)| i);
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
    let fast = set(loaded, FAST_SET)
        .map(|s| {
            s.steps
                .iter()
                .filter(|step| prefix(&step.run).is_some())
                .map(|step| step.run.join(" "))
                .collect()
        })
        .unwrap_or_default();
    Defaults { commands, fast }
}

pub fn defaults(folder: &Path) -> Defaults {
    from_loaded(&config::load(folder))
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

pub fn note(fast: &[String]) -> String {
    let rules = notchling_locale::delegate::builder_command_rules();
    if fast.is_empty() {
        return rules.to_string();
    }
    format!(
        "{} {rules}",
        notchling_locale::delegate::builder_run_checks(&fast.join("; "))
    )
}

#[cfg(test)]
#[path = "builder_checks_tests.rs"]
mod tests;
