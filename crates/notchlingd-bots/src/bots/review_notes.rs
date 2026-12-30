use super::is_bot;
use crate::bots_recipe::RunCtx;
use notchling_work::bots::review::MAX_CHANGED_LINES;
use notchling_work::github::{Error, Pull};

pub const HEAD_BACKOFF_BASE_MS: i64 = 60 * 60_000;
pub const HEAD_BACKOFF_MAX_MS: i64 = 24 * 60 * 60_000;
pub const REPEAT_NOTICE_AT: u32 = 3;
pub const DAILY_CAP_NOTE: &str = "Today's reviews are used up.";

pub(super) fn pulls_error_note(error: &Error) -> String {
    match error {
        Error::Forbidden | Error::Status(401 | 403) => {
            "GitHub refused the App's login.".to_string()
        }
        Error::NotFound => "GitHub could not find the repository.".to_string(),
        Error::RateLimited(_) | Error::Status(429) => "GitHub rate limit reached.".to_string(),
        Error::Server(code) => format!("GitHub server error ({code})."),
        Error::Timeout | Error::Unavailable(_) => "GitHub can't be reached.".to_string(),
        Error::Unreadable(why) => format!("GitHub reply unreadable: {why}"),
        Error::Refused(why) => format!("GitHub refused the request: {why}."),
        Error::Invalid(why) => format!("Invalid GitHub request: {why}."),
        Error::Status(code) => format!("GitHub answered {code}."),
    }
}

pub(super) fn add_reason(ctx: &RunCtx, note: &str) {
    match ctx.store.run_note(&ctx.run.id).ok().flatten() {
        Some(before) => ctx.keep_reason(&format!("{before} {note}")),
        None => ctx.keep_reason(note),
    }
}

pub(super) fn too_large_note(pull: u64, lines: Option<usize>) -> String {
    match lines {
        Some(n) => format!(
            "#{pull} is too large to review ({n} changed lines, the limit is {MAX_CHANGED_LINES})."
        ),
        None => format!("#{pull} is too large to review (GitHub didn't give its whole diff)."),
    }
}

pub(super) fn ready_to_review(
    fresh: &[Pull],
    mut is_waiting: impl FnMut(&Pull) -> bool,
) -> (Vec<&Pull>, usize) {
    let mut ready = Vec::new();
    let mut waiting = 0usize;
    for pull in fresh {
        if is_waiting(pull) {
            waiting += 1;
        } else {
            ready.push(pull);
        }
    }
    (ready, waiting)
}

pub fn head_backoff_ms(failures: u32) -> i64 {
    HEAD_BACKOFF_BASE_MS
        .saturating_mul(1i64 << failures.saturating_sub(1).min(16))
        .min(HEAD_BACKOFF_MAX_MS)
}

fn count_word(n: usize, one: &str, many: &str) -> String {
    if n == 1 {
        format!("1 {one}")
    } else {
        format!("{n} {many}")
    }
}

pub(super) fn empty_pass_note(
    pulls: &[Pull],
    eligible: &[Pull],
    fresh: &[Pull],
    waiting: usize,
    untrusted_labels: usize,
    pull_capped: usize,
) -> String {
    if pulls.iter().all(|p| p.closed) {
        return "Nothing to review (no open pull requests).".to_string();
    }
    if eligible.is_empty() {
        let bot_drafts = pulls
            .iter()
            .filter(|p| !p.closed && p.is_draft && is_bot(&p.author))
            .count();
        let untrusted = pulls
            .iter()
            .filter(|p| !p.closed && !(p.is_draft && is_bot(&p.author)))
            .count();
        let mut parts = Vec::new();
        if bot_drafts > 0 {
            parts.push(count_word(bot_drafts, "bot draft", "bot drafts"));
        }
        if untrusted > 0 {
            parts.push(count_word(
                untrusted,
                "untrusted author",
                "untrusted authors",
            ));
        }
        let open = bot_drafts + untrusted;
        return format!(
            "Nothing to review ({} skipped: {}).",
            count_word(open, "open pull request", "open pull requests"),
            parts.join(", ")
        );
    }
    if fresh.is_empty() {
        if untrusted_labels > 0 {
            return format!(
                "Nothing to review ({} skipped: label not trusted).",
                count_word(untrusted_labels, "open pull request", "open pull requests")
            );
        }
        return "Nothing to review (all open pull requests already seen).".to_string();
    }
    if waiting > 0 {
        return format!(
            "Nothing to review ({} waiting to retry after failure).",
            count_word(waiting, "open pull request", "open pull requests")
        );
    }
    if pull_capped > 0 {
        return "Nothing to review (daily limit reached for open pull requests).".to_string();
    }
    "Nothing reviewed in this run.".to_string()
}
