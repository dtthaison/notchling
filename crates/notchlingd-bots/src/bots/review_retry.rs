use super::{read_rules, Key, OneReview, ReviewHeads, MAX_PER_RUN};
use crate::bots_recipe::RunCtx;
use crate::bots_review_post::{backoff_ms, Done, FAILED, RETRY_MAX};
use notchling_work::bots::review::Findings;
use notchling_work::bots::review_parts::{left_files, left_unread};
use notchling_work::bots::review_post::PostRecord;
use notchling_work::bots::review_state::ReviewRow;
use notchling_work::github::{Error, Pull, Repo};
use serde_json::{json, Value};

pub const SCAN: u32 = 20;
pub const MOVED: &str = "moved";
pub const CLOSED: &str = "closed";
pub const PULL_NOT_FOUND: &str = "pull_not_found";
pub const PULL_UNREADABLE: &str = "pull_unreadable";
pub const REPOST_FAILED: &str = "repost_failed";

pub enum Repost {
    Busy,
    Unavailable,
    Done(PostRecord),
}

struct Saved {
    findings: Findings,
    model: String,
    left_out: Vec<String>,
    cut: bool,
    unread: bool,
}

fn saved_of(bytes: &[u8]) -> Option<Saved> {
    let report: Value = serde_json::from_slice(bytes).ok()?;
    let findings = serde_json::from_value(json!({
        "verdict": report.get("verdict")?,
        "findings": report.get("findings")?,
    }))
    .ok()?;
    let model = report
        .get("model")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string();
    Some(Saved {
        findings,
        model,
        left_out: left_files(&report),
        unread: left_unread(&report),
        cut: report.get("truncated").and_then(Value::as_bool) == Some(true),
    })
}

impl ReviewHeads {
    fn post_of(&self, ctx: &RunCtx, row: &ReviewRow) -> Option<PostRecord> {
        ctx.store
            .review_post(&row.project, &row.repo, row.pull, &row.head_sha)
            .ok()
            .flatten()
    }

    pub(super) fn retry_posts(&self, ctx: &RunCtx, repo: &Repo, root: &str) {
        if self.after.get().is_none() {
            return;
        }
        let now = ctx.clock.now_ms();
        let full = repo.full();
        let Ok(rows) = ctx.store.latest_reviews(&ctx.instance.project, SCAN) else {
            return;
        };
        let due: Vec<ReviewRow> = rows
            .into_iter()
            .filter(|row| !row.too_large && row.repo.eq_ignore_ascii_case(&full))
            .filter(|row| self.post_of(ctx, row).is_some_and(|p| p.due(now)))
            .take(MAX_PER_RUN)
            .collect();
        if due.is_empty() {
            return;
        }
        for row in &due {
            match self.github.pull(repo, row.pull, None) {
                Ok(page) => match page.fresh() {
                    Some(pull) if pull.closed => self.drop_post(ctx, row, CLOSED, now),
                    Some(pull) if pull.head_sha == row.head_sha => {
                        match self.repost(ctx, repo, root, &pull, row) {
                            Repost::Busy | Repost::Done(_) => {}
                            Repost::Unavailable => self.miss(ctx, repo, row, REPOST_FAILED, now),
                        }
                    }
                    Some(_) => self.drop_post(ctx, row, MOVED, now),
                    None => self.miss(ctx, repo, row, PULL_UNREADABLE, now),
                },
                Err(Error::NotFound) => self.miss(ctx, repo, row, PULL_NOT_FOUND, now),
                Err(_) => self.miss(ctx, repo, row, PULL_UNREADABLE, now),
            }
        }
    }

    fn miss(&self, ctx: &RunCtx, repo: &Repo, row: &ReviewRow, reason: &str, now: i64) {
        let Some(old) = self.post_of(ctx, row).filter(|p| p.due(now)) else {
            return;
        };
        let tries = old.tries + 1;
        let out = if tries < RETRY_MAX {
            PostRecord {
                tries,
                next_ms: now + backoff_ms(tries),
                changed_ms: now,
                ..old
            }
        } else {
            PostRecord {
                state: FAILED.into(),
                reason: Some(reason.into()),
                tries,
                settled: true,
                changed_ms: now,
                ..old
            }
        };
        let _ = ctx
            .store
            .put_review_post(&row.project, &row.repo, row.pull, &row.head_sha, &out);
        if out.settled {
            if let Some(after) = self.after.get() {
                after.gave_up(repo, row.pull, &row.head_sha, &out);
            }
        }
    }

    pub(super) fn settle_closed(&self, ctx: &RunCtx, repo: &Repo, pull: &Pull) {
        let row = ctx
            .store
            .review_at(
                &ctx.instance.project,
                &repo.full(),
                pull.number,
                &pull.head_sha,
            )
            .ok()
            .flatten();
        if let Some(row) = row {
            self.drop_post(ctx, &row, CLOSED, ctx.clock.now_ms());
        }
    }

    fn drop_post(&self, ctx: &RunCtx, row: &ReviewRow, reason: &str, now: i64) {
        let Some(old) = self.post_of(ctx, row).filter(|p| p.open() && !p.settled) else {
            return;
        };
        let out = PostRecord {
            state: FAILED.into(),
            reason: Some(reason.into()),
            settled: true,
            changed_ms: now,
            ..old
        };
        let _ = ctx
            .store
            .put_review_post(&row.project, &row.repo, row.pull, &row.head_sha, &out);
    }

    fn repost(
        &self,
        ctx: &RunCtx,
        repo: &Repo,
        root: &str,
        pull: &Pull,
        row: &ReviewRow,
    ) -> Repost {
        let Some(after) = self.after.get() else {
            return Repost::Unavailable;
        };
        let project = &ctx.instance.project;
        let key: Key = (
            project.clone(),
            repo.full(),
            pull.number,
            pull.head_sha.clone(),
        );
        let Some(_claim) = self.claim(&key) else {
            return Repost::Busy;
        };
        let Some(saved) = self
            .outputs
            .read(&row.output)
            .ok()
            .and_then(|bytes| saved_of(&bytes))
        else {
            return Repost::Unavailable;
        };
        let Some(diff) = self
            .github
            .review_diff(repo, pull.number)
            .ok()
            .and_then(|page| page.fresh())
        else {
            return Repost::Unavailable;
        };
        let settings = ctx.store.review_settings(project).unwrap_or_default();
        let read = read_rules(
            self.github.as_ref(),
            repo,
            &settings.rules_file,
            &pull.base_ref,
        );
        let (rules_missing, rules_unreadable) = read.notes(&settings.rules_file);
        Repost::Done(after.reviewed(&Done {
            project,
            organization: &ctx.instance.organization,
            root,
            repo,
            number: pull.number,
            head_sha: &pull.head_sha,
            diff: diff.text.expose(),
            findings: &saved.findings,
            model: &saved.model,
            rules_missing,
            rules_unreadable,
            left_out: &saved.left_out,
            cut: saved.cut,
            unread: saved.unread,
        }))
    }

    pub(super) fn post_again(
        &self,
        ctx: &RunCtx,
        repo: &Repo,
        root: &str,
        pull: &Pull,
    ) -> OneReview {
        let row = ctx
            .store
            .review_at(
                &ctx.instance.project,
                &repo.full(),
                pull.number,
                &pull.head_sha,
            )
            .ok()
            .flatten()
            .filter(|row| !row.too_large)
            .filter(|row| self.post_of(ctx, row).is_some_and(|p| p.open()));
        let Some(row) = row else {
            return OneReview::AlreadyDone;
        };
        match self.repost(ctx, repo, root, pull, &row) {
            Repost::Done(out) if out.posted() => OneReview::Reviewed,
            Repost::Done(out) => {
                let why = out.reason.as_deref().unwrap_or("unknown");
                ctx.keep_reason(&format!("Could not repost the saved review: {why}."));
                OneReview::Skipped
            }
            Repost::Busy => {
                ctx.keep_reason("This pull request is already being reviewed.");
                OneReview::Skipped
            }
            Repost::Unavailable => {
                ctx.keep_reason("Could not repost the saved review.");
                OneReview::Skipped
            }
        }
    }
}
