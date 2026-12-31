use crate::checks::ledger::{Example, Hit, Kind, Ledger, Print, Source};
use crate::checks::repo::main_root;
use crate::checks::rules::RulesStore;
use notchling_engine::delegate::command::CHECKS_FAILED;
use notchling_engine::delegate::outcome::Outcome;
use notchling_engine::delegate::watchdog::STALLED;
use std::path::Path;

pub const EXPIRED: &str = "expired";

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

fn why_of(outcome: &Outcome, what: &str) -> String {
    match what {
        STALLED => notchling_locale::delegate::stalled(
            &(outcome.quiet_secs.unwrap_or_default() / 60).to_string(),
        ),
        CHECKS_FAILED => notchling_locale::delegate::mistake_checks_failed().into(),
        _ => notchling_locale::delegate::mistake_expired().into(),
    }
}

pub fn account_id(raw: &str) -> String {
    if !raw.contains('@') {
        return raw.to_string();
    }
    let hash = raw
        .to_lowercase()
        .bytes()
        .fold(0xcbf2_9ce4_8422_2325_u64, |h, b| {
            (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3)
        });
    format!("account-{:08x}", hash >> 32)
}

pub fn hit_of(outcome: &Outcome, what: &str, folder: &str, job: &str, at_ms: i64) -> Hit {
    let unknown = "-";
    let account = outcome
        .account
        .as_ref()
        .or(outcome.attempt_accounts.last())
        .map_or_else(|| unknown.to_string(), |raw| account_id(raw));
    Hit {
        at_ms,
        session: job.to_string(),
        source: Source::Delegate,
        example: Example {
            run: Some(notchling_locale::delegate::mistake_example(
                what,
                outcome.tool.raw(),
                outcome.model.as_deref().unwrap_or(unknown),
                &account,
                &why_of(outcome, what),
            )),
            file: Some(folder.to_string()),
            line: None,
        },
    }
}

pub fn note(data_dir: &Path, outcome: &Outcome, folder: &str, job: &str, at_ms: i64) -> bool {
    let project = project_of(folder);
    super::own_failures::note(data_dir, outcome, &project, job, at_ms);
    let Some(what) = what_of(outcome) else {
        return false;
    };
    if outcome.limit_used_up || !RulesStore::at(data_dir).logs(&project) {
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
