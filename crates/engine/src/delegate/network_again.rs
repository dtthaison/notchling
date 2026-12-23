use super::agy_evidence::EditEvidence;
use super::deps::Deps;
use super::options::Options;
use super::outcome::Outcome;
use std::io::Write;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

pub(super) const WAITS: [Duration; 6] = [
    Duration::from_secs(20),
    Duration::from_secs(60),
    Duration::from_secs(120),
    Duration::from_secs(300),
    Duration::from_secs(600),
    Duration::from_secs(600),
];
const LOOK: Duration = Duration::from_millis(100);
const LEFT_AT_LEAST: Duration = Duration::from_secs(60);

fn wait(length: Duration, deps: &Deps) -> bool {
    let end = Instant::now() + length;
    while !deps.stop.load(Ordering::SeqCst) {
        if let Some(heard) = &deps.heard {
            heard();
        }
        let left = end.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return true;
        }
        std::thread::sleep(left.min(LOOK));
    }
    false
}

fn whole_cost(before: Option<f64>, after: Option<f64>) -> Option<f64> {
    match (before, after) {
        (Some(before), Some(after)) if after >= before => Some(after),
        (before, after) => sum(before, after),
    }
}

fn sum<T: std::ops::Add<Output = T>>(a: Option<T>, b: Option<T>) -> Option<T> {
    match (a, b) {
        (Some(a), Some(b)) => Some(a + b),
        (a, b) => a.or(b),
    }
}

fn joined(before: Vec<String>, after: Vec<String>) -> Vec<String> {
    let mut all = before;
    for one in after {
        if !all.contains(&one) {
            all.push(one);
        }
    }
    all
}

fn edits(before: Option<EditEvidence>, after: Option<EditEvidence>) -> Option<EditEvidence> {
    match (before, after) {
        (Some(EditEvidence::NoEdits), after) => after,
        (_, Some(EditEvidence::NoEdits)) => Some(EditEvidence::Unknown),
        (_, after) => after,
    }
}

pub(super) fn go_on(
    options: &Options,
    deps: &Deps,
    lost: fn(&Outcome) -> bool,
    once: &dyn Fn(&Options, &mut dyn Write) -> Outcome,
    err: &mut dyn Write,
) -> Outcome {
    let started = Instant::now();
    let mut outcome = once(options, err);
    for length in deps.network_waits {
        let left = options.timeout.saturating_sub(started.elapsed());
        if !deps.continue_after_network || !lost(&outcome) || left < *length + LEFT_AT_LEAST {
            break;
        }
        let Some(session) = outcome.session.clone().filter(|s| !s.is_empty()) else {
            break;
        };
        let _ = writeln!(err, "{}", crate::words::delegate::network_waiting());
        if !wait(*length, deps) {
            break;
        }
        let mut next = options.clone();
        next.session = Some(session);
        next.prompt = crate::words::delegate::continue_network().to_owned();
        next.timeout = options.timeout.saturating_sub(started.elapsed());
        let before = outcome;
        outcome = once(&next, err);
        outcome.media = joined(before.media, outcome.media);
        outcome.warnings = joined(before.warnings, outcome.warnings);
        outcome.declined = joined(before.declined, outcome.declined);
        outcome.agy_edit_evidence = edits(before.agy_edit_evidence, outcome.agy_edit_evidence);
        outcome.tokens = sum(before.tokens, outcome.tokens);
        outcome.cost_usd = whole_cost(before.cost_usd, outcome.cost_usd);
        outcome.session = outcome.session.or(before.session);
        outcome.seconds = started.elapsed().as_secs_f64();
    }
    outcome
}

#[cfg(test)]
#[path = "network_again_tests.rs"]
mod tests;
