use super::outcome::Outcome;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

const MIN_LEAD: Duration = Duration::from_secs(120);

pub fn reminder_after(timeout: Duration) -> Option<Duration> {
    let lead = (timeout * 3 / 20).max(MIN_LEAD);
    if lead >= timeout {
        return None;
    }
    Some(timeout - lead)
}

pub fn clock(at: SystemTime) -> String {
    let secs = at
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
        % 86_400;
    format!(
        "{:02}:{:02}:{:02} UTC",
        secs / 3_600,
        secs % 3_600 / 60,
        secs % 60
    )
}

pub fn notice(timeout: Duration, now: SystemTime) -> Option<String> {
    let reminder = reminder_after(timeout)?;
    Some(format!(
        "Notchling deadline: this job is stopped at {}. From {}, stop starting new work: commit what passes, write a handoff as your final reply (goal, state, decisions, next step, files, checks) and stop.",
        clock(now + timeout),
        clock(now + reminder)
    ))
}

pub fn brief(prompt: &str, timeout: Duration, now: SystemTime) -> String {
    match notice(timeout, now) {
        Some(notice) => format!("{prompt}\n\n{notice}"),
        None => prompt.to_string(),
    }
}

pub fn wrapped_up(o: &Outcome, timeout: Duration) -> bool {
    if o.timed_out || o.error.is_some() {
        return false;
    }
    reminder_after(timeout).is_some_and(|after| o.seconds >= after.as_secs_f64())
}

#[cfg(test)]
#[path = "handoff_tests.rs"]
mod tests;
