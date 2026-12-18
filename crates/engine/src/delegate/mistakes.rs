use super::command::CHECKS_FAILED;
use super::outcome::Outcome;
use super::watchdog::STALLED;
use crate::checks::ledger::{Example, Hit, Kind, Ledger, Print, Source};
use crate::checks::repo::main_root;
use crate::checks::rules::RulesStore;
use std::path::Path;

pub const EXPIRED: &str = "expired";
const MAX_WHY: usize = 200;

pub fn what_of(outcome: &Outcome) -> Option<&'static str> {
    match outcome.code.as_deref() {
        Some(STALLED) => Some(STALLED),
        Some(CHECKS_FAILED) => Some(CHECKS_FAILED),
        _ if outcome.timed_out => Some(EXPIRED),
        _ => None,
    }
}

pub fn print_of(what: &str, tool: &str) -> Print {
    Print {
        key: format!("delegate:{what}:{tool}"),
        kind: Kind::Other,
        coded: true,
    }
}

pub fn project_of(folder: &str) -> String {
    main_root(Path::new(folder))
        .map(|root| root.display().to_string())
        .unwrap_or_else(|| folder.to_string())
}

fn why_of(outcome: &Outcome) -> String {
    let why = outcome
        .error
        .as_deref()
        .or(outcome.checks.as_deref())
        .unwrap_or_default()
        .lines()
        .next()
        .unwrap_or_default()
        .trim();
    why.chars().take(MAX_WHY).collect()
}

pub fn hit_of(outcome: &Outcome, what: &str, folder: &str, job: &str, at_ms: i64) -> Hit {
    let unknown = "-";
    let account = outcome
        .account
        .as_ref()
        .or(outcome.attempt_accounts.last())
        .map_or(unknown, String::as_str);
    Hit {
        at_ms,
        session: job.to_string(),
        source: Source::Delegate,
        example: Example {
            run: Some(notchling_locale::delegate::mistake_example(
                what,
                outcome.tool.raw(),
                outcome.model.as_deref().unwrap_or(unknown),
                account,
                &why_of(outcome),
            )),
            file: Some(folder.to_string()),
            line: None,
        },
    }
}

pub fn note(data_dir: &Path, outcome: &Outcome, folder: &str, job: &str, at_ms: i64) -> bool {
    let Some(what) = what_of(outcome) else {
        return false;
    };
    let project = project_of(folder);
    if !RulesStore::at(data_dir).logs(&project) {
        return false;
    }
    let print = print_of(what, outcome.tool.raw());
    let hit = hit_of(outcome, what, folder, job, at_ms);
    Ledger::new(data_dir)
        .record_quiet(&project, &print, hit)
        .is_ok()
}

#[cfg(test)]
#[path = "mistakes_tests.rs"]
mod tests;
