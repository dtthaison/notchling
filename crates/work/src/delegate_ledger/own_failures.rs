use crate::checks::ledger::{Example, Hit, Kind, Ledger, Print, Source};
use crate::checks::rules::RulesStore;
use notchling_engine::delegate::outcome::Outcome;
use notchling_engine::delegate::watchdog::STALLED;
use std::path::Path;

pub const FD_EXHAUSTED: &str = "fd_exhausted";
pub const HUNG_BUILDER: &str = "hung_builder";
pub const KILLED_BY_ALARM: &str = "killed_by_alarm";

pub const DAEMON: &str = "daemon";

pub fn whats_of(outcome: &Outcome) -> Vec<&'static str> {
    let mut list = Vec::new();
    if outcome.code.as_deref() == Some(STALLED) && outcome.ended_unclean {
        list.push(HUNG_BUILDER);
    }
    if outcome.timed_out {
        list.push(KILLED_BY_ALARM);
    }
    list
}

pub fn print_of(what: &str, area: &str) -> Print {
    Print {
        key: format!("notchling:{what}:{area}"),
        kind: Kind::Other,
        coded: true,
    }
}

fn why_of(what: &str) -> &'static str {
    match what {
        FD_EXHAUSTED => notchling_locale::delegate::own_fd_exhausted(),
        HUNG_BUILDER => notchling_locale::delegate::own_hung_builder(),
        _ => notchling_locale::delegate::own_killed_by_alarm(),
    }
}

pub fn record(
    data_dir: &Path,
    project: &str,
    what: &str,
    area: &str,
    (job, at_ms): (&str, i64),
) -> bool {
    if !RulesStore::at(data_dir).logs(project) {
        return false;
    }
    let hit = Hit {
        at_ms,
        session: job.to_string(),
        source: Source::Own,
        example: Example {
            run: Some(notchling_locale::delegate::own_failure_example(
                what,
                area,
                why_of(what),
            )),
            file: Some(project.to_string()),
            line: None,
        },
    };
    Ledger::new(data_dir)
        .record_quiet(project, &print_of(what, area), hit)
        .is_ok()
}

pub fn note(data_dir: &Path, outcome: &Outcome, project: &str, job: &str, at_ms: i64) -> usize {
    whats_of(outcome)
        .into_iter()
        .filter(|what| record(data_dir, project, what, outcome.tool.raw(), (job, at_ms)))
        .count()
}

#[cfg(test)]
#[path = "own_failures_tests.rs"]
mod tests;
