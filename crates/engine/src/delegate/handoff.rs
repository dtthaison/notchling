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
    let total = at
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let (days, secs) = (total / 86_400, total % 86_400);
    let (year, month, day) = civil(days as i64);
    format!(
        "{year:04}-{month:02}-{day:02} {:02}:{:02}:{:02} UTC",
        secs / 3_600,
        secs % 3_600 / 60,
        secs % 60
    )
}

fn civil(days: i64) -> (i64, i64, i64) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    (year, month, day)
}

pub fn notice(timeout: Duration, now: SystemTime) -> Option<String> {
    let reminder = reminder_after(timeout)?;
    Some(format!(
        "Notchling deadline: this job is stopped at {}. From {}, stop starting new work: write a handoff as your final reply (goal, state, decisions, next step, files, checks) and stop.",
        clock(now + timeout),
        clock(now + reminder)
    ))
}

pub const RULES: &str = "How to work on this job: read the task map or index named above first, if there is one; read narrowly (search first, then about 150 lines at a time); change only what the task needs (no tidying of nearby code; name dead code in the handoff instead of deleting it); where the task is unclear, pick the likeliest reading, keep going and list each assumption in the handoff; build and test what you touched and run the project's checks before you end, each command under a time limit; near the time or tool-call limit, stop and write a handoff as your final reply (goal, state, decisions, next step, files, checks); the caller commits.";

pub const RULES_NO_COMMANDS: &str = "How to work on this job: read the task map or index named above first, if there is one; read narrowly (search first, then about 150 lines at a time); change only what the task needs (no tidying of nearby code; name dead code in the handoff instead of deleting it); where the task is unclear, pick the likeliest reading, keep going and list each assumption in the handoff; near the time or tool-call limit, stop and write a handoff as your final reply (goal, state, decisions, next step, files); the caller builds, tests and commits.";

pub const RULES_SANDBOX: &str = "How to work on this job: read the task map or index named above first, if there is one; read narrowly (search first, then about 150 lines at a time); change only what the task needs (no tidying of nearby code; name dead code in the handoff instead of deleting it); where the task is unclear, pick the likeliest reading, keep going and list each assumption in the handoff; your shell runs in a sandbox: it writes only inside this folder and /tmp, has no network, and can't write .git, so build and test only what you touched with the target folder under /tmp (CARGO_TARGET_DIR, cargo --locked), each command under a time limit, and never retry a command with the sandbox bypassed; the caller commits; near the time or tool-call limit, stop and write a handoff as your final reply (goal, state, decisions, next step, files, checks).";

pub fn with_sandbox_rules(prompt: &str) -> String {
    format!("{prompt}\n\n{RULES_SANDBOX}")
}

pub fn with_rules(prompt: &str, write: bool, runs_commands: bool) -> String {
    match (write, runs_commands) {
        (false, _) => prompt.to_string(),
        (true, true) => format!("{prompt}\n\n{RULES}"),
        (true, false) => format!("{prompt}\n\n{RULES_NO_COMMANDS}"),
    }
}

pub fn with_checks(prompt: &str, commands: &[String]) -> String {
    if commands.is_empty() {
        return prompt.to_string();
    }
    format!(
        "{prompt}\n\n{}",
        notchling_locale::delegate::run_these_checks(&commands.join(", "))
    )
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
