use crate::bots_first_asks::on_job;
use crate::bots_recipe::{CancelToken, Recipe, RecipeOutcome, RunCtx};
use crate::bots_review_ports::{NoSetupNotices, Reviewed, Reviewer, Setup, SetupNotices};
use crate::bots_review_post::AfterReview;
use in_parts::{part_verdict, Whole};
use notchling_locale as t;
use notchling_work::bots::outputs::{NewOutput, OutputStore, Trust};
use notchling_work::bots::review::{
    changed_lines, failed_report, report, too_large_report, ReportInput, Severity,
    MAX_CHANGED_LINES, REPORT_KIND, REPORT_MIME,
};
use notchling_work::bots::review_post::{labeled_by, rules_text};
use notchling_work::bots::review_state::{Poll, ReviewRow};
use notchling_work::bots::templates::HEADS_RECIPE;
use notchling_work::bots::Instance;
use notchling_work::github::{
    Error, Etag, GitHub, Page, PollState, Pull, Repo, GH_NOT_FOUND, GH_SIGNED_OUT, MAX_DIFF,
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
pub use notes::{head_backoff_ms, HEAD_BACKOFF_BASE_MS, HEAD_BACKOFF_MAX_MS, REPEAT_NOTICE_AT};
const MAX_TRACKED: usize = 2000;
const DAY_MS: i64 = 86_400_000;
const VERDICT_FAILED: &str = "failed";
const VERDICT_TOO_LARGE: &str = "too_large";

type Key = (String, String, u64, String);
type PullKey = (String, String, u64);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum FailureKind {
    Review,
    List,
}

impl FailureKind {
    fn other(self) -> FailureKind {
        match self {
            FailureKind::Review => FailureKind::List,
            FailureKind::List => FailureKind::Review,
        }
    }
}

#[derive(Default)]
struct Tally {
    claimed: HashSet<Key>,
    attempts: HashMap<Key, u32>,
    backoff: HashMap<Key, (u32, i64)>,
    consecutive_failures: HashMap<(FailureKind, String), u32>,
    failure_told: HashSet<(FailureKind, String)>,
    told: HashSet<(Setup, i64)>,
    labels: HashMap<PullKey, (String, String, bool)>,
    kept: Vec<(Key, HashMap<String, Option<Reviewed>>)>,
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
        let mut tally = self.tally();
        tally.attempts.remove(key);
        tally.backoff.remove(key);
        tally.kept.retain(|(kept, _)| kept != key);
    }

    fn waiting(&self, key: &Key, now: i64) -> bool {
        self.tally()
            .backoff
            .get(key)
            .is_some_and(|(_, retry_at)| now < *retry_at)
    }

    fn back_off(&self, key: &Key, now: i64) {
        let mut tally = self.tally();
        if tally.backoff.len() >= MAX_TRACKED {
            tally.backoff.clear();
        }
        let entry = tally.backoff.entry(key.clone()).or_insert((0, now));
        entry.0 += 1;
        entry.1 = now.saturating_add(head_backoff_ms(entry.0));
    }

    fn note_failure(&self, project: &str, kind: FailureKind, reason: &str) {
        let key = (kind, project.to_string());
        let count = {
            let mut tally = self.tally();
            let count = tally.consecutive_failures.entry(key.clone()).or_insert(0);
            *count += 1;
            let current = *count;
            if current >= REPEAT_NOTICE_AT && tally.failure_told.insert(key) {
                Some(current)
            } else {
                None
            }
        };
        if let Some(count) = count {
            self.notices.repeated_failure(project, reason, count);
        }
    }

    fn clear_failures(&self, project: &str, kind: FailureKind) {
        let key = (kind, project.to_string());
        let other = (kind.other(), project.to_string());
        let clear_notice = {
            let mut tally = self.tally();
            tally.consecutive_failures.remove(&key);
            let had = tally.failure_told.remove(&key);
            (kind == FailureKind::Review || had) && !tally.failure_told.contains(&other)
        };
        if clear_notice {
            self.notices.clear_failures(project);
        }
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
    !(pull.is_draft && is_bot(&pull.author)) && asked_for(pull, repo, trusted)
}

fn asked_for(pull: &Pull, repo: &Repo, trusted: &[String]) -> bool {
    !pull.closed
        && (pull.has_label(REVIEW_LABEL)
            || pull.author.eq_ignore_ascii_case(repo.owner())
            || trusted.iter().any(|t| t.eq_ignore_ascii_case(&pull.author)))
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
    Saved { findings: u32, reviewed: bool },
    Skipped { reason: String },
    Busy,
    Moved,
    Limit { resets_at: i64 },
    Capped,
    PullCapped,
    Short,
    Waits,
    Stopped,
}

#[derive(Clone, Copy)]
enum Outcome {
    Reviewed,
    InParts { unread: bool, mixed: bool },
    TooLarge,
    Failed,
}

struct Pass<'a> {
    recipe: &'a ReviewHeads,
    ctx: &'a RunCtx,
    cancel: &'a CancelToken,
    repo: Repo,
    root: String,
    said: notes::Reasons,
    asked: bool,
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
        if self.asked {
            let row = store
                .review_at(project, repo, pull.number, &pull.head_sha)
                .map_err(|_| ())?;
            return Ok(row.is_some_and(|row| row.verdict != VERDICT_FAILED));
        }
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

    fn say(&self, why: &str) {
        self.said.add_reason(self.ctx, why);
    }

    fn skip(&self, why: &str) -> Step {
        self.say(why);
        Step::Skipped {
            reason: why.to_string(),
        }
    }

    fn give_up(&self, key: &Key, pull: &Pull, repo: &str, permanent: bool, why: &str) -> Step {
        if !permanent && self.recipe.failed_once(key) < MAX_ATTEMPTS {
            self.recipe.back_off(key, self.ctx.clock.now_ms());
            return self.skip(why);
        }
        let bytes = failed_report(&input(repo, pull, "", false));
        let step = self.save(pull, repo, &bytes, None, Outcome::Failed);
        if matches!(step, Step::Saved { .. }) {
            self.say(why);
        }
        step
    }

    fn step(&self, pull: &Pull) -> Step {
        self.said.on(Some(pull.number));
        let repo = self.repo.full();
        let _job = on_job(format!("pull {repo}#{}", pull.number));
        let key: Key = (
            self.instance().project.clone(),
            repo.clone(),
            pull.number,
            pull.head_sha.clone(),
        );
        match self.reviewed(&repo, pull) {
            Ok(true) => {
                return Step::Saved {
                    findings: 0,
                    reviewed: true,
                }
            }
            Ok(false) => {}
            Err(()) => return self.skip(t::bots::review_note_saved_unread()),
        }
        let Some(_claim) = self.recipe.claim(&key) else {
            return Step::Busy;
        };
        match self.reviewed(&repo, pull) {
            Ok(true) => {
                return Step::Saved {
                    findings: 0,
                    reviewed: true,
                }
            }
            Ok(false) => {}
            Err(()) => return self.skip(t::bots::review_note_saved_unread()),
        }
        let pull_who = pull_quota_who(&self.instance().project, &repo, pull.number);
        match self
            .ctx
            .store
            .quota_used(&pull_who, PULL_QUOTA_KIND, self.ctx.clock.now_ms())
        {
            Ok(used) if used >= PULL_DAILY_CAP && !self.recipe.has_kept(&key) => {
                self.say(t::bots::review_note_pull_cap());
                return Step::PullCapped;
            }
            Ok(_) => {}
            Err(_) => return self.skip(t::bots::review_note_limit_unread()),
        }
        if !self.recipe.reviewer.has_room() {
            self.say(t::delegate::pool_none_has_room());
            return Step::Waits;
        }
        let diff = match self.recipe.github.review_diff(&self.repo, pull.number) {
            Ok(page) => match page.fresh() {
                Some(diff) => diff,
                None => {
                    return self.give_up(&key, pull, &repo, false, t::bots::review_note_no_diff())
                }
            },
            Err(error) if permanent(&error) => {
                let why = notes::too_large_note(pull.number, None);
                self.said.add_too_large(self.ctx, pull.number, &why);
                let bytes = too_large_report(&input(&repo, pull, "", true));
                return self.save(pull, &repo, &bytes, None, Outcome::TooLarge);
            }
            Err(Error::RateLimited(_)) => {
                self.recipe.back_off(&key, self.ctx.clock.now_ms());
                return self.skip(t::bots::review_note_rate());
            }
            Err(error) => return self.give_up(&key, pull, &repo, false, &error.to_string()),
        };
        if self.moved(pull) {
            return Step::Moved;
        }
        let text = diff.text.expose();
        let lines = changed_lines(text);
        if diff.truncated || lines > MAX_CHANGED_LINES || text.len() > MAX_DIFF {
            return self.in_parts(&key, pull, &repo, &diff, lines);
        }
        if self.cancel.is_cancelled() {
            self.say(t::bots::review_note_cancelled());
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
            Ok(Some(0)) => {
                self.say(t::bots::review_note_used_up());
                return Step::Capped;
            }
            Ok(Some(_)) => {
                self.say(t::bots::review_note_pull_cap());
                return Step::PullCapped;
            }
            Err(_) => return self.skip(t::bots::review_note_limit_unreserved()),
        }
        let request = self.request(pull, &repo, text, diff.truncated, rules, None);
        let result = self.recipe.reviewer.review(&request, self.cancel);
        let note = self.recipe.reviewer.take_note();
        match result {
            Ok(done) => {
                if let Some(note) = note {
                    self.said.add_remark(self.ctx, &note);
                }
                let bytes = report(
                    &input(&repo, pull, &done.model, diff.truncated),
                    &done.findings,
                );
                self.finish(
                    pull,
                    &repo,
                    Whole {
                        diff: text,
                        bytes: &bytes,
                        done: &done,
                        read: &read,
                        rules_file: &settings.rules_file,
                        left: &[],
                        cut: false,
                        unread: false,
                        outcome: Outcome::Reviewed,
                    },
                )
            }
            Err(error) => self.review_failed(&key, pull, &repo, error, note),
        }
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
            let key: Key = (
                instance.project.clone(),
                repo.to_string(),
                pull.number,
                pull.head_sha.clone(),
            );
            self.recipe.back_off(&key, now);
            return self.skip(t::bots::review_note_report_unsaved());
        };
        let found = done.map(|done| &done.findings);
        let count = |severity| found.map_or(0, |f| f.count(severity));
        let mixed = matches!(outcome, Outcome::InParts { mixed: true, .. });
        let (verdict, not_reviewed, reviewed) = match outcome {
            Outcome::Reviewed => (found.map_or("", |f| f.verdict.as_str()), false, true),
            Outcome::InParts { unread, .. } => {
                let verdict = found.map_or("", |f| part_verdict(f.verdict, unread));
                (verdict, false, true)
            }
            Outcome::TooLarge => (VERDICT_TOO_LARGE, true, false),
            Outcome::Failed => (VERDICT_FAILED, true, false),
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
            model: done.filter(|_| !mixed).map(|done| done.model.clone()),
        };
        match self.ctx.store.add_review(&row) {
            Ok(_) => {
                self.recipe.forget(&(
                    row.project.clone(),
                    row.repo.clone(),
                    row.pull,
                    row.head_sha.clone(),
                ));
                if reviewed {
                    self.recipe
                        .clear_failures(&row.project, FailureKind::Review);
                }
                Step::Saved {
                    findings: row.total,
                    reviewed,
                }
            }
            Err(_) => {
                let key: Key = (
                    instance.project.clone(),
                    repo.to_string(),
                    pull.number,
                    pull.head_sha.clone(),
                );
                self.recipe.back_off(&key, now);
                self.skip(t::bots::review_note_row_unsaved())
            }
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

    fn target(&self) -> (String, String) {
        self.reviewer
            .pick()
            .unwrap_or_else(|| (crate::bots_digest::TOOL.to_string(), String::new()))
    }

    fn delegated(&self) -> bool {
        true
    }

    fn refusals(&self) -> Option<String> {
        self.reviewer.refusals()
    }

    fn run(&self, ctx: RunCtx, cancel: CancelToken) -> RecipeOutcome {
        let project = ctx.instance.project.clone();
        let Ok(mapped) = ctx.store.project_repo(&project) else {
            ctx.keep_reason(t::bots::review_note_project_unread());
            return RecipeOutcome::Blocked;
        };
        let Some(mapped) = mapped else {
            self.missing(Setup::NoRepo, ctx.clock.now_ms());
            ctx.keep_reason(t::bots::review_note_no_repo());
            return RecipeOutcome::Blocked;
        };
        let Ok(repo) = Repo::parse(&mapped.repo) else {
            self.missing(Setup::NoRepo, ctx.clock.now_ms());
            ctx.keep_reason(t::bots::review_note_bad_repo());
            return RecipeOutcome::Blocked;
        };
        self.retry_posts(&ctx, &repo, &mapped.root);
        if !self.reviewer.ready() {
            self.missing(Setup::NoPick, ctx.clock.now_ms());
            ctx.keep_reason(t::bots::review_note_no_model());
            return RecipeOutcome::Blocked;
        }
        let Ok(saved) = ctx.store.poll(BOT, &project) else {
            let reason = t::bots::review_note_state_unread();
            self.note_failure(&project, FailureKind::List, reason);
            return ctx.failed(reason);
        };
        let sent = saved.etag.as_deref().and_then(Etag::new);
        let page = match self.github.open_pulls(&repo, sent.as_ref()) {
            Ok(Page::NotModified { .. }) => {
                self.clear_failures(&project, FailureKind::List);
                ctx.keep_reason(t::bots::review_note_unchanged());
                return RecipeOutcome::Pass;
            }
            Ok(page) => page,
            Err(Error::Unavailable(GH_NOT_FOUND)) => {
                self.missing(Setup::NoGh, ctx.clock.now_ms());
                ctx.keep_reason(t::bots::review_note_no_gh());
                return RecipeOutcome::Blocked;
            }
            Err(Error::Unavailable(GH_SIGNED_OUT)) => {
                self.missing(Setup::NoAuth, ctx.clock.now_ms());
                ctx.keep_reason(t::bots::review_note_gh_signed_out());
                return RecipeOutcome::Blocked;
            }
            Err(error) => {
                let reason = notes::pulls_error_note(&error);
                self.note_failure(&project, FailureKind::List, &reason);
                return ctx.failed(&reason);
            }
        };
        let fresh_etag = page.etag().map(|e| e.as_str().to_string());
        let Some(pulls) = page.fresh() else {
            let reason = t::bots::review_note_no_list();
            self.note_failure(&project, FailureKind::List, reason);
            return ctx.failed(reason);
        };
        self.clear_failures(&project, FailureKind::List);
        let mut state = PollState::from_json(&saved.state);
        state.forget_closed(&repo, &pulls);
        let mut own = authors::OwnAuthors::new(self.github.as_ref(), &repo, &mapped.trusted);
        let eligible: Vec<Pull> = pulls
            .iter()
            .filter(|p| wanted(p, &repo, &own.trusted_for(p)))
            .cloned()
            .collect();
        let candidates = state.new_heads(&repo, &eligible);
        let fresh: Vec<Pull> = candidates
            .iter()
            .filter(|p| self.label_ok(&project, p, &repo, &own.trusted_for(p)))
            .cloned()
            .collect();
        let untrusted_labels = candidates.len().saturating_sub(fresh.len());
        let mut complete = fresh.len() <= MAX_PER_RUN && !own.unread();
        let mut found = 0u32;
        let mut saved_any = false;
        let mut skipped = false;
        let mut capped = false;
        let mut short = false;
        let mut pull_capped = 0usize;
        let mut last_reason: Option<String> = None;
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
            said: Default::default(),
            asked: false,
        };
        let now = ctx.clock.now_ms();
        let (mut ordered, waiting) = notes::ready_to_review(&fresh, |p| {
            let key: Key = (project.clone(), repo.full(), p.number, p.head_sha.clone());
            self.waiting(&key, now)
        });
        if waiting > 0 {
            complete = false;
        }
        ordered.sort_by_key(|p| {
            self.tried(&(project.clone(), repo.full(), p.number, p.head_sha.clone()))
        });
        for pull in ordered.into_iter().take(MAX_PER_RUN) {
            if cancel.is_cancelled() {
                persist(&state, saved.etag.clone());
                pass.said.on(None);
                pass.say(t::bots::review_note_cancelled());
                return RecipeOutcome::Failed;
            }
            let step = pass.step(pull);
            if let Some(note) = self.reviewer.take_note() {
                pass.said.add_remark(&ctx, &note);
                last_reason = Some(note);
            }
            match step {
                Step::Saved { findings, reviewed } => {
                    found += findings;
                    saved_any = true;
                    if !reviewed {
                        last_reason =
                            last_reason.or_else(|| ctx.store.run_note(&ctx.run.id).ok().flatten());
                    }
                    state.mark(&repo, pull.number, &pull.head_sha);
                    persist(&state, saved.etag.clone());
                }
                Step::Skipped { reason } => {
                    complete = false;
                    skipped = true;
                    last_reason = Some(reason);
                }
                Step::Busy | Step::Moved => complete = false,
                Step::PullCapped => {
                    complete = false;
                    pull_capped += 1;
                }
                Step::Short | Step::Waits => {
                    complete = false;
                    short = true;
                }
                Step::Capped => {
                    complete = false;
                    capped = true;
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
            let reason =
                last_reason.unwrap_or_else(|| t::bots::review_note_unfinished().to_string());
            self.note_failure(&project, FailureKind::Review, &reason);
            return RecipeOutcome::Failed;
        }
        if capped && !saved_any {
            return RecipeOutcome::Pass;
        }
        if !saved_any && !short {
            let note = notes::empty_pass_note(
                &pulls,
                &eligible,
                &fresh,
                waiting,
                untrusted_labels,
                pull_capped,
            );
            ctx.keep_reason(&note);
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
            ctx.keep_reason(t::bots::review_note_no_repo());
            return OneReview::NotWanted;
        };
        let Ok(repo) = Repo::parse(&mapped.repo) else {
            ctx.keep_reason(t::bots::review_note_bad_repo());
            return OneReview::NotWanted;
        };
        let Some(pull) = self
            .github
            .pull(&repo, number, None)
            .ok()
            .and_then(|page| page.fresh())
        else {
            ctx.keep_reason(t::bots::review_note_pull_unread());
            return OneReview::Skipped;
        };
        if pull.closed {
            self.settle_closed(ctx, &repo, &pull);
            ctx.keep_reason(t::bots::review_note_pull_closed());
            return OneReview::NotWanted;
        }
        let trusted = authors::OwnAuthors::new(self.github.as_ref(), &repo, &mapped.trusted)
            .trusted_for(&pull);
        if !asked_for(&pull, &repo, &trusted) || !self.label_ok(project, &pull, &repo, &trusted) {
            ctx.keep_reason(t::bots::review_note_untrusted());
            return OneReview::NotWanted;
        }
        let pass = Pass {
            recipe: self,
            ctx,
            cancel,
            repo,
            root: mapped.root.clone(),
            said: Default::default(),
            asked: true,
        };
        match pass.reviewed(&pass.repo.full(), &pull) {
            Ok(true) => return self.post_again(ctx, &pass.repo, &mapped.root, &pull),
            Ok(false) => {}
            Err(()) => {
                ctx.keep_reason(t::bots::review_note_saved_unread());
                return OneReview::Skipped;
            }
        }
        match pass.step(&pull) {
            Step::Saved { .. } => OneReview::Reviewed,
            Step::Skipped { .. } | Step::Waits => OneReview::Skipped,
            Step::Busy => {
                ctx.keep_reason(t::bots::review_note_busy());
                OneReview::Skipped
            }
            Step::Moved => {
                ctx.keep_reason(t::bots::review_note_head_moved());
                OneReview::Skipped
            }
            Step::Capped | Step::PullCapped | Step::Short => OneReview::Capped,
            Step::Limit { .. } => OneReview::Limit,
            Step::Stopped => OneReview::Stopped,
        }
    }
}

#[path = "review_authors.rs"]
mod authors;

#[path = "review_in_parts.rs"]
mod in_parts;

#[path = "review_notes.rs"]
mod notes;

#[path = "review_retry.rs"]
mod retry;

#[path = "review_poll.rs"]
pub mod poll;

#[path = "review_ops.rs"]
pub mod ops;
