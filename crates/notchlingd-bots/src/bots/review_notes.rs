use super::is_bot;
use notchling_work::github::Pull;

pub const HEAD_BACKOFF_BASE_MS: i64 = 60 * 60_000;
pub const HEAD_BACKOFF_MAX_MS: i64 = 24 * 60 * 60_000;
pub const REPEAT_NOTICE_AT: u32 = 3;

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
