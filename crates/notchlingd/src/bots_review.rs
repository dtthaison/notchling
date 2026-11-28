use crate::bots_recipe::{CancelToken, Recipe, RecipeOutcome, RunCtx};
use crate::bots_review_ports::{ReviewError, ReviewRequest, Reviewer};
use notchling_engine::bots::outputs::{NewOutput, OutputStore, Trust};
use notchling_engine::bots::review::{
    changed_lines, report, too_large_report, Findings, ReportInput, Severity, MAX_CHANGED_LINES,
    REPORT_KIND, REPORT_MIME,
};
use notchling_engine::bots::review_state::{Poll, ReviewRow};
use notchling_engine::bots::templates::HEADS_RECIPE;
use notchling_engine::bots::Instance;
use notchling_engine::github::{Etag, GitHub, Page, PollState, Pull, Repo};
use std::sync::Arc;

pub const BOT: &str = "reviewer";
pub const REVIEW_LABEL: &str = "notchling:review";
pub const MAX_PER_RUN: usize = 5;
pub const TOOL: &str = "agy";

pub struct ReviewHeads {
    github: Arc<dyn GitHub>,
    reviewer: Arc<dyn Reviewer>,
    outputs: Arc<OutputStore>,
}

impl ReviewHeads {
    pub fn new(
        github: Arc<dyn GitHub>,
        reviewer: Arc<dyn Reviewer>,
        outputs: Arc<OutputStore>,
    ) -> ReviewHeads {
        ReviewHeads {
            github,
            reviewer,
            outputs,
        }
    }
}

fn is_bot(login: &str) -> bool {
    login.ends_with("[bot]")
}

pub fn wanted(pull: &Pull, repo: &Repo, trusted: &[String]) -> bool {
    if pull.is_draft && is_bot(&pull.author) {
        return false;
    }
    if pull.has_label(REVIEW_LABEL) {
        return true;
    }
    pull.author.eq_ignore_ascii_case(repo.owner())
        || trusted.iter().any(|t| t.eq_ignore_ascii_case(&pull.author))
}

enum Step {
    Saved { findings: u32 },
    Skipped,
    Limit { resets_at: i64 },
    Stopped,
}

struct Pass<'a> {
    recipe: &'a ReviewHeads,
    ctx: &'a RunCtx,
    cancel: &'a CancelToken,
    repo: Repo,
}

impl Pass<'_> {
    fn instance(&self) -> &Instance {
        &self.ctx.instance
    }

    fn step(&self, pull: &Pull) -> Step {
        let project = &self.instance().project;
        let repo = self.repo.full();
        match self
            .ctx
            .store
            .has_review(project, &repo, pull.number, &pull.head_sha)
        {
            Ok(true) => return Step::Saved { findings: 0 },
            Ok(false) => {}
            Err(_) => return Step::Skipped,
        }
        let Some(diff) = self
            .recipe
            .github
            .pull_diff(&self.repo, pull.number, None)
            .ok()
            .and_then(|page| page.fresh())
        else {
            return Step::Skipped;
        };
        let text = diff.text.expose();
        fn input<'a>(
            repo: &'a str,
            pull: &'a Pull,
            model: &'a str,
            truncated: bool,
        ) -> ReportInput<'a> {
            ReportInput {
                repo,
                number: pull.number,
                head_sha: &pull.head_sha,
                model,
                truncated,
            }
        }
        let too_large = diff.truncated || changed_lines(text) > MAX_CHANGED_LINES;
        let (bytes, found) = if too_large {
            (
                too_large_report(&input(&repo, pull, "", diff.truncated)),
                None,
            )
        } else {
            if self.cancel.is_cancelled() {
                return Step::Stopped;
            }
            let request = ReviewRequest {
                repo: repo.clone(),
                number: pull.number,
                head_sha: pull.head_sha.clone(),
                base_ref: pull.base_ref.clone(),
                title: pull.title.expose().to_string(),
                body: pull.body.expose().to_string(),
                diff: text.to_string(),
                truncated: diff.truncated,
            };
            match self.recipe.reviewer.review(&request, self.cancel) {
                Ok(done) => (
                    report(
                        &input(&repo, pull, &done.model, diff.truncated),
                        &done.findings,
                    ),
                    Some(done.findings),
                ),
                Err(ReviewError::Limit { resets_at }) => return Step::Limit { resets_at },
                Err(ReviewError::Cancelled) => return Step::Stopped,
                Err(_) => return Step::Skipped,
            }
        };
        self.save(pull, &repo, &bytes, found.as_ref(), too_large)
    }

    fn save(
        &self,
        pull: &Pull,
        repo: &str,
        bytes: &[u8],
        found: Option<&Findings>,
        too_large: bool,
    ) -> Step {
        let instance = self.instance();
        let now = self.ctx.clock.now_ms();
        let new = NewOutput {
            kind: REPORT_KIND,
            mime: REPORT_MIME,
            run: &self.ctx.run.id,
            item: None,
            bot: BOT,
            project: &instance.project,
            trust: Trust::Bot,
            created_ms: now,
        };
        let Ok(sha) = self.recipe.outputs.put(&self.ctx.store, &new, bytes) else {
            return Step::Skipped;
        };
        let count = |severity| found.map_or(0, |f| f.count(severity));
        let row = ReviewRow {
            project: instance.project.clone(),
            repo: repo.to_string(),
            pull: pull.number,
            head_sha: pull.head_sha.clone(),
            run: self.ctx.run.id.clone(),
            output: sha,
            verdict: if too_large {
                "too_large".to_string()
            } else {
                found.map_or("", |f| f.verdict.as_str()).to_string()
            },
            total: found.map_or(0, |f| f.findings.len() as u32),
            high: count(Severity::High),
            medium: count(Severity::Medium),
            low: count(Severity::Low),
            too_large,
            created_ms: now,
        };
        match self.ctx.store.add_review(&row) {
            Ok(_) => Step::Saved {
                findings: row.total,
            },
            Err(_) => Step::Skipped,
        }
    }
}

impl Recipe for ReviewHeads {
    fn name(&self) -> &str {
        HEADS_RECIPE
    }

    fn tool(&self) -> String {
        self.reviewer.tool().unwrap_or_else(|| TOOL.to_string())
    }

    fn run(&self, ctx: RunCtx, cancel: CancelToken) -> RecipeOutcome {
        let project = ctx.instance.project.clone();
        let Ok(Some(mapped)) = ctx.store.project_repo(&project) else {
            return RecipeOutcome::Blocked;
        };
        let Ok(repo) = Repo::parse(&mapped.repo) else {
            return RecipeOutcome::Blocked;
        };
        let Ok(saved) = ctx.store.poll(BOT, &project) else {
            return RecipeOutcome::Failed;
        };
        let sent = saved.etag.as_deref().and_then(Etag::new);
        let page = match self.github.open_pulls(&repo, sent.as_ref()) {
            Ok(Page::NotModified { .. }) => return RecipeOutcome::Pass,
            Ok(page) => page,
            Err(_) => return RecipeOutcome::Failed,
        };
        let fresh_etag = page.etag().map(|e| e.as_str().to_string());
        let Some(pulls) = page.fresh() else {
            return RecipeOutcome::Failed;
        };
        let mut state = PollState::from_json(&saved.state);
        state.forget_closed(&repo, &pulls);
        let eligible: Vec<Pull> = pulls
            .iter()
            .filter(|p| wanted(p, &repo, &mapped.trusted))
            .cloned()
            .collect();
        let fresh = state.new_heads(&repo, &eligible);
        let mut complete = fresh.len() <= MAX_PER_RUN;
        let mut found = 0u32;
        let mut saved_any = false;
        let persist = |state: &PollState, etag: Option<String>| {
            let poll = Poll {
                etag,
                state: state.to_json(),
            };
            let _ = ctx.store.set_poll(BOT, &project, &poll);
        };
        let pass = Pass {
            recipe: self,
            ctx: &ctx,
            cancel: &cancel,
            repo: repo.clone(),
        };
        for pull in fresh.iter().take(MAX_PER_RUN) {
            if cancel.is_cancelled() {
                persist(&state, saved.etag.clone());
                return RecipeOutcome::Failed;
            }
            match pass.step(pull) {
                Step::Saved { findings } => {
                    found += findings;
                    saved_any = true;
                    state.mark(&repo, pull.number, &pull.head_sha);
                    persist(&state, saved.etag.clone());
                }
                Step::Skipped => complete = false,
                Step::Limit { resets_at } => {
                    persist(&state, saved.etag.clone());
                    return RecipeOutcome::LimitHit { resets_at };
                }
                Step::Stopped => {
                    persist(&state, saved.etag.clone());
                    return RecipeOutcome::Failed;
                }
            }
        }
        let etag = if complete {
            fresh_etag
        } else {
            saved.etag.clone()
        };
        persist(&state, etag);
        if !complete && !saved_any {
            return RecipeOutcome::Failed;
        }
        if found > 0 {
            RecipeOutcome::Issues
        } else {
            RecipeOutcome::Pass
        }
    }
}
