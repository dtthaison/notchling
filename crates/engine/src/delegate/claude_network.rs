use super::claude_run;
use super::deps::{ClaudeDone, Deps};
use super::network_again;
use super::options::Options;
use super::outcome::Outcome;
use crate::transcript::errors::{NETWORK_KINDS, SLEPT_KIND};
use std::io::Write;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

const LOST: [&str; 9] = [
    "Connection dropped",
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
    let named = outcome
        .api_error
        .as_deref()
        .is_some_and(|kind| kind == SLEPT_KIND || NETWORK_KINDS.contains(&kind));
    let said = |error: &str| {
        error.starts_with("API Error:") && LOST.iter().any(|sign| error.contains(sign))
    };
    !outcome.timed_out && outcome.error.as_deref().is_some_and(|e| named || said(e))
}

pub(super) fn run(options: &Options, deps: &Deps, err: &mut dyn Write) -> Outcome {
    if deps.tools_off {
        return claude_run::run(options, deps);
    }
    let ran = Arc::new(AtomicBool::new(false));
    let mut quiet = deps.clone();
    quiet.claude_done = deps.claude_done.as_ref().map(|_| {
        let ran = ran.clone();
        let done: ClaudeDone = Arc::new(move |_, _| ran.store(true, Ordering::SeqCst));
        done
    });
    let once = |options: &Options, _: &mut dyn Write| claude_run::run(options, &quiet);
    let outcome = network_again::go_on(options, deps, lost, &once, err);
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
