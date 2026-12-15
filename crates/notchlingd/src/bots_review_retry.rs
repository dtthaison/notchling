use super::{read_rules, Key, OneReview, ReviewHeads, MAX_PER_RUN};
use crate::bots_recipe::RunCtx;
use crate::bots_review_post::{Done, FAILED};
use notchling_engine::bots::review::Findings;
use notchling_engine::bots::review_post::PostRecord;
use notchling_engine::bots::review_state::ReviewRow;
use notchling_engine::github::{Pull, Repo};
use serde_json::{json, Value};

pub const SCAN: u32 = 20;
pub const MOVED: &str = "moved";

struct Saved {
    findings: Findings,
    model: String,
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
    Some(Saved { findings, model })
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
        let Some(pulls) = self
            .github
            .open_pulls(repo, None)
            .ok()
            .and_then(|page| page.fresh())
        else {
            return;
        };
        for row in &due {
            match pulls.iter().find(|p| p.number == row.pull) {
                Some(pull) if pull.head_sha == row.head_sha => {
                    self.repost(ctx, repo, root, pull, row);
                }
                _ => self.drop_post(ctx, row, now),
            }
        }
    }

    fn drop_post(&self, ctx: &RunCtx, row: &ReviewRow, now: i64) {
        let Some(old) = self.post_of(ctx, row) else {
            return;
        };
        let out = PostRecord {
            state: FAILED.into(),
            reason: Some(MOVED.into()),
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
    ) -> Option<PostRecord> {
        let after = self.after.get()?;
        let project = &ctx.instance.project;
        let key: Key = (
            project.clone(),
            repo.full(),
            pull.number,
            pull.head_sha.clone(),
        );
        let _claim = self.claim(&key)?;
        let saved = saved_of(&self.outputs.read(&row.output).ok()?)?;
        let diff = self
            .github
            .pull_diff(repo, pull.number, None)
            .ok()?
            .fresh()?;
        let settings = ctx.store.review_settings(project).unwrap_or_default();
        let read = read_rules(
            self.github.as_ref(),
            repo,
            &settings.rules_file,
            &pull.base_ref,
        );
        let (rules_missing, rules_unreadable) = read.notes(&settings.rules_file);
        Some(after.reviewed(&Done {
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
            Some(out) if out.posted() => OneReview::Reviewed,
            _ => OneReview::Skipped,
        }
    }
}
