use super::claude_run;
use super::deps::{ClaudeDone, Deps};
use super::options::Options;
use super::outcome::Outcome;
use std::io::Write;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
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
const LOST: [&str; 8] = [
    "Connection lost",
    "The response stopped arriving",
    "Can't reach the API server",
    "No internet route",
    "went to sleep mid-response",
    "Connection refused",
    "Unable to connect to API (",
    "Unable to connect to API. Check your internet",
];

pub(super) fn lost(outcome: &Outcome) -> bool {
    !outcome.timed_out
        && outcome.error.as_deref().is_some_and(|error| {
            error.starts_with("API Error:") && LOST.iter().any(|sign| error.contains(sign))
        })
}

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

pub(super) fn run(
    options: &Options,
    deps: &Deps,
    waits: &[Duration],
    err: &mut dyn Write,
) -> Outcome {
    let started = Instant::now();
    let ran = Arc::new(AtomicBool::new(false));
    let mut quiet = deps.clone();
    quiet.claude_done = deps.claude_done.as_ref().map(|_| {
        let ran = ran.clone();
        let done: ClaudeDone = Arc::new(move |_, _| ran.store(true, Ordering::SeqCst));
        done
    });
    let mut outcome = claude_run::run(options, &quiet);
    for length in waits {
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
        outcome = claude_run::run(&next, &quiet);
        outcome.tokens = sum(before.tokens, outcome.tokens);
        outcome.cost_usd = whole_cost(before.cost_usd, outcome.cost_usd);
        outcome.session = outcome.session.or(before.session);
        outcome.seconds = started.elapsed().as_secs_f64();
    }
    if let (true, Some(done), Some(target)) = (
        ran.load(Ordering::SeqCst),
        &deps.claude_done,
        &deps.claude_target,
    ) {
        done(target, &outcome);
    }
    outcome
}

#[cfg(test)]
#[path = "claude_network_tests.rs"]
mod tests;
