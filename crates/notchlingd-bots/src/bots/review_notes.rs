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

pub(super) fn pulls_error_note(error: &Error) -> String {
    match error {
        Error::Forbidden | Error::Status(401 | 403) => {
            t::bots::review_note_github_login().to_string()
        }
        Error::NotFound => t::bots::review_note_github_no_repo().to_string(),
        Error::RateLimited(_) | Error::Status(429) => t::bots::review_note_rate().to_string(),
        Error::Server(code) => t::bots::review_note_github_server(&code.to_string()),
        Error::Timeout | Error::Unavailable(_) => t::bots::review_note_github_down().to_string(),
        Error::Unreadable(why) => t::bots::review_note_github_unreadable(why),
        Error::Refused(why) => t::bots::review_note_github_refused(why),
        Error::Invalid(why) => t::bots::review_note_github_invalid(why),
        Error::Status(code) => t::bots::review_note_github_status(&code.to_string()),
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
    let pull = pull.to_string();
    match lines {
        Some(n) => t::bots::review_note_too_large_lines(
            &pull,
            &n.to_string(),
            &MAX_CHANGED_LINES.to_string(),
        ),
        None => t::bots::review_note_too_large_unknown(&pull),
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

pub(super) fn empty_pass_note(
    pulls: &[Pull],
    eligible: &[Pull],
    fresh: &[Pull],
    waiting: usize,
    untrusted_labels: usize,
    pull_capped: usize,
) -> String {
    if pulls.iter().all(|p| p.closed) {
        return t::bots::review_note_none_open().to_string();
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
            parts.push(t::bots::review_note_bot_drafts(bot_drafts));
        }
        if untrusted > 0 {
            parts.push(t::bots::review_note_untrusted_authors(untrusted));
        }
        let open = t::bots::review_note_open_pulls(bot_drafts + untrusted);
        return t::bots::review_note_skipped(&open, &parts.join(", "));
    }
    if fresh.is_empty() {
        if untrusted_labels > 0 {
            let open = t::bots::review_note_open_pulls(untrusted_labels);
            return t::bots::review_note_skipped_label(&open);
        }
        return t::bots::review_note_all_seen().to_string();
    }
    if waiting > 0 {
        return t::bots::review_note_waiting(&t::bots::review_note_open_pulls(waiting));
    }
    if pull_capped > 0 {
        return t::bots::review_note_all_capped().to_string();
    }
    t::bots::review_note_nothing().to_string()
}

#[cfg(test)]
#[path = "review_notes_tests.rs"]
mod review_notes_tests;
