use crate::bots_recipe::{CancelToken, Recipe, RecipeOutcome, RunCtx};
use crate::bots_review_ports::{
    NoSetupNotices, ReviewError, ReviewRequest, Reviewed, Reviewer, Setup, SetupNotices,
};
use crate::bots_review_post::{AfterReview, Done, PENDING};
use notchling_work::bots::outputs::{NewOutput, OutputStore, Trust};
use notchling_work::bots::review::{
    changed_lines, failed_report, report, too_large_report, ReportInput, Severity,
    MAX_CHANGED_LINES, REPORT_KIND, REPORT_MIME,
};
use notchling_work::bots::review_post::{labeled_by, rules_text, PostRecord};
use notchling_work::bots::review_state::{Poll, ReviewRow};
use notchling_work::bots::templates::HEADS_RECIPE;
use notchling_work::bots::Instance;
use notchling_work::github::{
    Error, Etag, GitHub, Page, PollState, Pull, Repo, GH_NOT_FOUND, GH_SIGNED_OUT,
};
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex, OnceLock};

pub const BOT: &str = "reviewer";
pub const REVIEW_LABEL: &str = "notchling:review";
pub const MAX_PER_RUN: usize = 5;
pub const MAX_ATTEMPTS: u32 = 2;
pub const MAX_WALLS: u32 = 3;
pub const REVIEW_DAILY_CAP: u32 = 40;
pub const PULL_DAILY_CAP: u32 = 6;
pub const QUOTA_KIND: &str = "review.model";
pub const PULL_QUOTA_KIND: &str = "review.pull";
const MAX_TRACKED: usize = 2000;
const DAY_MS: i64 = 86_400_000;
const VERDICT_FAILED: &str = "failed";
const VERDICT_TOO_LARGE: &str = "too_large";

type Key = (String, String, u64, String);
type PullKey = (String, String, u64);

#[derive(Default)]
struct Tally {
    claimed: HashSet<Key>,
    attempts: HashMap<Key, u32>,
    told: HashSet<(Setup, i64)>,
    labels: HashMap<PullKey, (String, String, bool)>,
}

pub fn pull_quota_who(project: &str, repo: &str, number: u64) -> String {
    format!("pull:{project}:{}#{number}", repo.to_ascii_lowercase())
}

pub(crate) enum RulesRead {
    Found(String),
    Missing,
    Unreadable,
}

impl RulesRead {
    fn text(&self) -> Option<String> {
        match self {
            RulesRead::Found(text) => Some(text.clone()),
            _ => None,
        }
    }

    pub(crate) fn notes<'a>(&self, file: &'a str) -> (Option<&'a str>, Option<&'a str>) {
        match self {
            RulesRead::Found(_) => (None, None),
            RulesRead::Missing => (Some(file), None),
            RulesRead::Unreadable => (None, Some(file)),
        }
    }
}

pub(crate) fn read_rules(github: &dyn GitHub, repo: &Repo, file: &str, base: &str) -> RulesRead {
    match github.file_at(repo, file, base) {
        Ok(Some(text)) => RulesRead::Found(rules_text(&text)),
        Ok(None) => RulesRead::Missing,
        Err(_) => RulesRead::Unreadable,
    }
}

pub struct ReviewHeads {
    github: Arc<dyn GitHub>,
    reviewer: Arc<dyn Reviewer>,
    outputs: Arc<OutputStore>,
    notices: Arc<dyn SetupNotices>,
    tally: Mutex<Tally>,
    after: OnceLock<Arc<dyn AfterReview>>,
}

struct Claim<'a> {
    heads: &'a ReviewHeads,
    key: Key,
}

impl Drop for Claim<'_> {
    fn drop(&mut self) {
        self.heads.tally().claimed.remove(&self.key);
    }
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
            notices: Arc::new(NoSetupNotices),
            tally: Mutex::new(Tally::default()),
            after: OnceLock::new(),
        }
    }

    pub fn with_notices(mut self, notices: Arc<dyn SetupNotices>) -> ReviewHeads {
        self.notices = notices;
        self
    }

    pub fn bind_after(&self, after: Arc<dyn AfterReview>) {
        let _ = self.after.set(after);
    }

    fn missing(&self, what: Setup, now: i64) {
        let day = now.div_euclid(DAY_MS);
        if self.tally().told.insert((what, day)) {
            self.notices.missing(what, day);
        }
    }

    fn tally(&self) -> std::sync::MutexGuard<'_, Tally> {
        self.tally.lock().unwrap_or_else(|e| e.into_inner())
    }

    #[cfg(test)]
    pub(crate) fn hold_for_tests(&self, key: Key) -> Option<impl Sized + '_> {
        self.claim(&key)
    }

    fn claim(&self, key: &Key) -> Option<Claim<'_>> {
        self.tally().claimed.insert(key.clone()).then(|| Claim {
            heads: self,
            key: key.clone(),
        })
    }

    fn failed_once(&self, key: &Key) -> u32 {
        let mut tally = self.tally();
        if tally.attempts.len() >= MAX_TRACKED {
            tally.attempts.clear();
        }
        let count = tally.attempts.entry(key.clone()).or_insert(0);
        *count += 1;
        *count
    }

    fn tried(&self, key: &Key) -> u32 {
        self.tally().attempts.get(key).copied().unwrap_or(0)
    }

    fn forget(&self, key: &Key) {
        self.tally().attempts.remove(key);
    }

    fn label_ok(&self, project: &str, pull: &Pull, repo: &Repo, trusted: &[String]) -> bool {
        if !label_only(pull, repo, trusted) {
            return true;
        }
        let key: PullKey = (project.to_string(), repo.full(), pull.number);
        if let Some((head, updated, ok)) = self.tally().labels.get(&key) {
            if *head == pull.head_sha && *updated == pull.updated_at {
                return *ok;
            }
        }
        let Ok(ok) = labeled_by(
            self.github.as_ref(),
            repo,
            pull.number,
            REVIEW_LABEL,
            &label_allowed(repo, trusted),
        ) else {
            return false;
        };
        let mut tally = self.tally();
        if tally.labels.len() >= MAX_TRACKED {
            tally.labels.clear();
        }
        tally
            .labels
            .insert(key, (pull.head_sha.clone(), pull.updated_at.clone(), ok));
        ok
    }
}

fn permanent(error: &Error) -> bool {
    matches!(error, Error::Status(406 | 413 | 422))
}

fn is_bot(login: &str) -> bool {
    login.ends_with("[bot]")
}

pub fn wanted(pull: &Pull, repo: &Repo, trusted: &[String]) -> bool {
    if pull.closed {
        return false;
    }
    if pull.is_draft && is_bot(&pull.author) {
        return false;
    }
    if pull.has_label(REVIEW_LABEL) {
        return true;
    }
    pull.author.eq_ignore_ascii_case(repo.owner())
        || trusted.iter().any(|t| t.eq_ignore_ascii_case(&pull.author))
}

fn label_only(pull: &Pull, repo: &Repo, trusted: &[String]) -> bool {
    !(pull.author.eq_ignore_ascii_case(repo.owner())
        || trusted.iter().any(|t| t.eq_ignore_ascii_case(&pull.author)))
}

fn label_allowed<'a>(repo: &'a Repo, trusted: &'a [String]) -> impl Fn(&str) -> bool + 'a {
    move |actor: &str| {
        actor.eq_ignore_ascii_case(repo.owner())
            || trusted.iter().any(|t| t.eq_ignore_ascii_case(actor))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OneReview {
    Reviewed,
    AlreadyDone,
    NotWanted,
    Skipped,
    Capped,
    Limit,
    Stopped,
}

enum Step {
    Saved { findings: u32 },
    Skipped,
    Busy,
    Moved,
    Limit { resets_at: i64 },
    Capped,
    PullCapped,
    Stopped,
}

enum Outcome {
    Reviewed,
    TooLarge,
    Failed,
}

struct Pass<'a> {
    recipe: &'a ReviewHeads,
    ctx: &'a RunCtx,
    cancel: &'a CancelToken,
    repo: Repo,
    root: String,
}

fn input<'a>(repo: &'a str, pull: &'a Pull, model: &'a str, truncated: bool) -> ReportInput<'a> {
    ReportInput {
        repo,
        number: pull.number,
        head_sha: &pull.head_sha,
        model,
        truncated,
    }
}

impl Pass<'_> {
    fn instance(&self) -> &Instance {
        &self.ctx.instance
    }

    fn reviewed(&self, repo: &str, pull: &Pull) -> Result<bool, ()> {
        let project = &self.instance().project;
        let store = &self.ctx.store;
        if store
            .has_review(project, repo, pull.number, &pull.head_sha)
            .map_err(|_| ())?
        {
            return Ok(true);
        }
        store
            .has_head_review(project, &pull.head_sha)
            .map_err(|_| ())
    }

    fn moved(&self, pull: &Pull) -> bool {
        self.recipe
            .github
            .pull(&self.repo, pull.number, None)
            .ok()
            .and_then(|page| page.fresh())
            .is_some_and(|now| now.head_sha != pull.head_sha)
    }

    fn give_up(&self, key: &Key, pull: &Pull, repo: &str, permanent: bool) -> Step {
        if !permanent && self.recipe.failed_once(key) < MAX_ATTEMPTS {
            return Step::Skipped;
        }
        let bytes = failed_report(&input(repo, pull, "", false));
        self.save(pull, repo, &bytes, None, Outcome::Failed)
    }

    fn step(&self, pull: &Pull) -> Step {
        let repo = self.repo.full();
        let key: Key = (
            self.instance().project.clone(),
            repo.clone(),
            pull.number,
            pull.head_sha.clone(),
        );
        match self.reviewed(&repo, pull) {
            Ok(true) => return Step::Saved { findings: 0 },
            Ok(false) => {}
            Err(()) => return Step::Skipped,
        }
        let Some(_claim) = self.recipe.claim(&key) else {
            return Step::Busy;
        };
        match self.reviewed(&repo, pull) {
            Ok(true) => return Step::Saved { findings: 0 },
            Ok(false) => {}
            Err(()) => return Step::Skipped,
        }
        let pull_who = pull_quota_who(&self.instance().project, &repo, pull.number);
        match self
            .ctx
            .store
            .quota_used(&pull_who, PULL_QUOTA_KIND, self.ctx.clock.now_ms())
        {
            Ok(used) if used >= PULL_DAILY_CAP => return Step::PullCapped,
            Ok(_) => {}
            Err(_) => return Step::Skipped,
        }
        let diff = match self.recipe.github.pull_diff(&self.repo, pull.number, None) {
            Ok(page) => match page.fresh() {
                Some(diff) => diff,
                None => return self.give_up(&key, pull, &repo, false),
            },
            Err(error) if permanent(&error) => {
                let bytes = too_large_report(&input(&repo, pull, "", true));
                return self.save(pull, &repo, &bytes, None, Outcome::TooLarge);
            }
            Err(Error::RateLimited(_)) => return Step::Skipped,
            Err(_) => return self.give_up(&key, pull, &repo, false),
        };
        if self.moved(pull) {
            return Step::Moved;
        }
        let text = diff.text.expose();
        if diff.truncated || changed_lines(text) > MAX_CHANGED_LINES {
            let bytes = too_large_report(&input(&repo, pull, "", diff.truncated));
            return self.save(pull, &repo, &bytes, None, Outcome::TooLarge);
        }
        if self.cancel.is_cancelled() {
            return Step::Stopped;
        }
        let settings = self
            .ctx
            .store
            .review_settings(&self.instance().project)
            .unwrap_or_default();
        let read = read_rules(
            self.recipe.github.as_ref(),
            &self.repo,
            &settings.rules_file,
            &pull.base_ref,
        );
        let rules = read.text();
        let who = format!("project:{}", self.instance().project);
        let wants = [
            (who.as_str(), QUOTA_KIND, REVIEW_DAILY_CAP),
            (pull_who.as_str(), PULL_QUOTA_KIND, PULL_DAILY_CAP),
        ];
        match self.ctx.store.take_quotas(&wants, self.ctx.clock.now_ms()) {
            Ok(None) => {}
            Ok(Some(0)) => return Step::Capped,
            Ok(Some(_)) => return Step::PullCapped,
            Err(_) => return Step::Skipped,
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
            rules,
        };
        match self.recipe.reviewer.review(&request, self.cancel) {
            Ok(done) => {
                let bytes = report(
                    &input(&repo, pull, &done.model, diff.truncated),
                    &done.findings,
                );
                self.mark_pending(&repo, pull);
                let step = self.save(pull, &repo, &bytes, Some(&done), Outcome::Reviewed);
                let (rules_missing, rules_unreadable) = read.notes(&settings.rules_file);
                if let (Step::Saved { .. }, Some(after)) = (&step, self.recipe.after.get()) {
                    after.reviewed(&Done {
                        project: &self.instance().project,
                        organization: &self.instance().organization,
                        root: &self.root,
                        repo: &self.repo,
                        number: pull.number,
                        head_sha: &pull.head_sha,
                        diff: text,
                        findings: &done.findings,
                        model: &done.model,
                        rules_missing,
                        rules_unreadable,
                    });
                }
                step
            }
            Err(ReviewError::Limit { resets_at }) => Step::Limit { resets_at },
            Err(ReviewError::ReplyLimit { resets_at }) => {
                if self.recipe.failed_once(&key) < MAX_WALLS {
                    Step::Limit { resets_at }
                } else {
                    self.give_up(&key, pull, &repo, true)
                }
            }
            Err(ReviewError::Cancelled) => Step::Stopped,
            Err(ReviewError::NoPick) => Step::Skipped,
            Err(ReviewError::Unparsable) => self.give_up(&key, pull, &repo, true),
            Err(ReviewError::Failed) => self.give_up(&key, pull, &repo, false),
        }
    }

    fn mark_pending(&self, repo: &str, pull: &Pull) {
        if self.recipe.after.get().is_none() {
            return;
        }
        let pending = PostRecord {
            state: PENDING.into(),
            changed_ms: self.ctx.clock.now_ms(),
            ..Default::default()
        };
        let _ = self.ctx.store.put_review_post(
            &self.instance().project,
            repo,
            pull.number,
            &pull.head_sha,
            &pending,
        );
    }

    fn save(
        &self,
        pull: &Pull,
        repo: &str,
        bytes: &[u8],
        done: Option<&Reviewed>,
        outcome: Outcome,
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
        let found = done.map(|done| &done.findings);
        let count = |severity| found.map_or(0, |f| f.count(severity));
        let (verdict, not_reviewed) = match outcome {
            Outcome::Reviewed => (found.map_or("", |f| f.verdict.as_str()), false),
            Outcome::TooLarge => (VERDICT_TOO_LARGE, true),
            Outcome::Failed => (VERDICT_FAILED, true),
        };
        let row = ReviewRow {
            project: instance.project.clone(),
            repo: repo.to_string(),
            pull: pull.number,
            head_sha: pull.head_sha.clone(),
            run: self.ctx.run.id.clone(),
            output: sha,
            verdict: verdict.to_string(),
            total: found.map_or(0, |f| f.findings.len() as u32),
            high: count(Severity::High),
            medium: count(Severity::Medium),
            low: count(Severity::Low),
            too_large: not_reviewed,
            created_ms: now,
            model: done.map(|done| done.model.clone()),
        };
        match self.ctx.store.add_review(&row) {
            Ok(_) => {
                self.recipe.forget(&(
                    row.project.clone(),
                    row.repo.clone(),
                    row.pull,
                    row.head_sha.clone(),
                ));
                Step::Saved {
                    findings: row.total,
                }
            }
            Err(_) => Step::Skipped,
        }
    }
}

impl Recipe for ReviewHeads {
    fn name(&self) -> &str {
        HEADS_RECIPE
    }

    fn tool(&self) -> String {
        self.reviewer
            .tool()
            .unwrap_or_else(|| crate::bots_digest::TOOL.to_string())
    }

    fn delegated(&self) -> bool {
        true
    }

    fn run(&self, ctx: RunCtx, cancel: CancelToken) -> RecipeOutcome {
        let project = ctx.instance.project.clone();
        let Ok(mapped) = ctx.store.project_repo(&project) else {
            return RecipeOutcome::Blocked;
        };
        let Some(mapped) = mapped else {
            self.missing(Setup::NoRepo, ctx.clock.now_ms());
            return RecipeOutcome::Blocked;
        };
        let Ok(repo) = Repo::parse(&mapped.repo) else {
            self.missing(Setup::NoRepo, ctx.clock.now_ms());
            return RecipeOutcome::Blocked;
        };
        self.retry_posts(&ctx, &repo, &mapped.root);
        if !self.reviewer.ready() {
            self.missing(Setup::NoPick, ctx.clock.now_ms());
            return RecipeOutcome::Blocked;
        }
        let Ok(saved) = ctx.store.poll(BOT, &project) else {
            return RecipeOutcome::Failed;
        };
        let sent = saved.etag.as_deref().and_then(Etag::new);
        let page = match self.github.open_pulls(&repo, sent.as_ref()) {
            Ok(Page::NotModified { .. }) => return RecipeOutcome::Pass,
            Ok(page) => page,
            Err(Error::Unavailable(GH_NOT_FOUND)) => {
                self.missing(Setup::NoGh, ctx.clock.now_ms());
                return RecipeOutcome::Blocked;
            }
            Err(Error::Unavailable(GH_SIGNED_OUT)) => {
                self.missing(Setup::NoAuth, ctx.clock.now_ms());
                return RecipeOutcome::Blocked;
            }
            Err(error) => return ctx.failed(&error.to_string()),
        };
        let fresh_etag = page.etag().map(|e| e.as_str().to_string());
        let Some(pulls) = page.fresh() else {
            return RecipeOutcome::Failed;
        };
        let mut state = PollState::from_json(&saved.state);
        state.forget_closed(&repo, &pulls);
        let mut own = authors::OwnAuthors::new(self.github.as_ref(), &repo, &mapped.trusted);
        let eligible: Vec<Pull> = pulls
            .iter()
            .filter(|p| wanted(p, &repo, &own.trusted_for(p)))
            .cloned()
            .collect();
        let fresh: Vec<Pull> = state
            .new_heads(&repo, &eligible)
            .into_iter()
            .filter(|p| self.label_ok(&project, p, &repo, &own.trusted_for(p)))
            .collect();
        let mut complete = fresh.len() <= MAX_PER_RUN && !own.unread();
        let mut found = 0u32;
        let mut saved_any = false;
        let mut skipped = false;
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
            root: mapped.root.clone(),
        };
        let mut ordered: Vec<&Pull> = fresh.iter().collect();
        ordered.sort_by_key(|p| {
            self.tried(&(project.clone(), repo.full(), p.number, p.head_sha.clone()))
        });
        for pull in ordered.into_iter().take(MAX_PER_RUN) {
            if cancel.is_cancelled() {
                persist(&state, saved.etag.clone());
                return RecipeOutcome::Failed;
            }
            let step = pass.step(pull);
            if let Some(note) = self.reviewer.take_note() {
                let _ = ctx.store.set_run_note(&ctx.run.id, &note);
            }
            match step {
                Step::Saved { findings } => {
                    found += findings;
                    saved_any = true;
                    state.mark(&repo, pull.number, &pull.head_sha);
                    persist(&state, saved.etag.clone());
                }
                Step::Skipped => {
                    complete = false;
                    skipped = true;
                }
                Step::Busy | Step::Moved | Step::PullCapped => complete = false,
                Step::Capped => {
                    complete = false;
                    skipped = true;
                    break;
                }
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
        if skipped && !saved_any {
            return RecipeOutcome::Failed;
        }
        if found > 0 {
            RecipeOutcome::Issues
        } else {
            RecipeOutcome::Pass
        }
    }
}

impl ReviewHeads {
    pub fn review_one(&self, ctx: &RunCtx, cancel: &CancelToken, number: u64) -> OneReview {
        let project = &ctx.instance.project;
        let Ok(Some(mapped)) = ctx.store.project_repo(project) else {
            return OneReview::NotWanted;
        };
        let Ok(repo) = Repo::parse(&mapped.repo) else {
            return OneReview::NotWanted;
        };
        let Some(pull) = self
            .github
            .pull(&repo, number, None)
            .ok()
            .and_then(|page| page.fresh())
        else {
            return OneReview::Skipped;
        };
        if pull.closed {
            self.settle_closed(ctx, &repo, &pull);
            return OneReview::NotWanted;
        }
        let trusted = authors::OwnAuthors::new(self.github.as_ref(), &repo, &mapped.trusted)
            .trusted_for(&pull);
        if !wanted(&pull, &repo, &trusted) || !self.label_ok(project, &pull, &repo, &trusted) {
            return OneReview::NotWanted;
        }
        let pass = Pass {
            recipe: self,
            ctx,
            cancel,
            repo,
            root: mapped.root.clone(),
        };
        match pass.reviewed(&pass.repo.full(), &pull) {
            Ok(true) => return self.post_again(ctx, &pass.repo, &mapped.root, &pull),
            Ok(false) => {}
            Err(()) => return OneReview::Skipped,
        }
        match pass.step(&pull) {
            Step::Saved { .. } => OneReview::Reviewed,
            Step::Skipped | Step::Busy | Step::Moved => OneReview::Skipped,
            Step::Capped | Step::PullCapped => OneReview::Capped,
            Step::Limit { .. } => OneReview::Limit,
            Step::Stopped => OneReview::Stopped,
        }
    }
}

#[path = "review_authors.rs"]
mod authors;

#[path = "review_retry.rs"]
mod retry;

#[path = "review_poll.rs"]
pub mod poll;

#[path = "review_ops.rs"]
pub mod ops;
