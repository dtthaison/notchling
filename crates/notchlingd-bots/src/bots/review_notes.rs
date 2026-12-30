use super::is_bot;
use crate::bots_recipe::RunCtx;
use notchling_engine::inbox::REASON_MAX;
use notchling_locale as t;
use notchling_work::bots::review::MAX_CHANGED_LINES;
use notchling_work::github::{Error, Pull};
use std::cell::{Cell, RefCell};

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

const FORMS: usize = 3;
const SHORT_REASON: usize = 80;

struct Said {
    pull: Option<u64>,
    forms: [String; FORMS],
}

#[derive(Default)]
pub(super) struct Reasons {
    pull: Cell<Option<u64>>,
    said: RefCell<Vec<Said>>,
}

fn same(text: &str) -> [String; FORMS] {
    [text.to_string(), text.to_string(), text.to_string()]
}

fn clipped(text: &str) -> String {
    if text.chars().count() <= SHORT_REASON {
        return text.to_string();
    }
    let kept: String = text.chars().take(SHORT_REASON - 1).collect();
    format!("{}…", kept.trim_end())
}

fn names(text: &str, pull: u64) -> bool {
    let mark = format!("#{pull}");
    text.match_indices(&mark)
        .any(|(at, _)| !text[at + mark.len()..].starts_with(|c: char| c.is_ascii_digit()))
}

fn composed(said: &[Said], form: usize) -> String {
    let mut pulls = said.iter().filter_map(|s| s.pull);
    let first = pulls.next();
    let many = pulls.any(|pull| Some(pull) != first);
    let lines: Vec<String> = said
        .iter()
        .filter(|s| !s.forms[form].is_empty())
        .map(|s| {
            let text = &s.forms[form];
            match s.pull {
                Some(pull) if many && !names(text, pull) => format!("#{pull}: {text}"),
                _ => text.clone(),
            }
        })
        .collect();
    lines.join(" ")
}

impl Reasons {
    pub(super) fn on(&self, pull: Option<u64>) {
        self.pull.set(pull);
    }

    pub(super) fn add_reason(&self, ctx: &RunCtx, note: &str) {
        self.add(ctx, [note.to_string(), note.to_string(), clipped(note)]);
    }

    pub(super) fn add_remark(&self, ctx: &RunCtx, note: &str) {
        self.add(ctx, [note.to_string(), note.to_string(), String::new()]);
    }

    pub(super) fn add_too_large(&self, ctx: &RunCtx, pull: u64, why: &str) {
        let bare = t::bots::review_run_too_large(&pull.to_string());
        self.add(ctx, [why.to_string(), why.to_string(), bare]);
    }

    pub(super) fn add(&self, ctx: &RunCtx, forms: [String; FORMS]) {
        let mut said = self.said.borrow_mut();
        if said.is_empty() {
            if let Some(before) = ctx.store.run_note(&ctx.run.id).ok().flatten() {
                said.push(Said {
                    pull: None,
                    forms: same(&before),
                });
            }
        }
        let pull = self.pull.get();
        if !said
            .iter()
            .any(|s| s.pull == pull && s.forms[0] == forms[0])
        {
            said.push(Said { pull, forms });
        }
        let note = (0..FORMS)
            .map(|form| composed(&said, form))
            .find(|note| note.chars().count() <= REASON_MAX)
            .unwrap_or_else(|| composed(&said, FORMS - 1));
        ctx.keep_reason(&note);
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

#[cfg(test)]
#[path = "review_notes_tests.rs"]
mod review_notes_tests;
