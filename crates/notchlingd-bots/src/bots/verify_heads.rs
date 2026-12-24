use crate::bots_recipe::{CancelToken, Recipe, RecipeOutcome, RunCtx};
use crate::bots_verify::head::HeadVerdict;
use crate::bots_verify::post::Poster;
use crate::bots_verify::{Target, Verifier};
use notchling_engine::forge::{CheckRun, Forge, ForgeError, ForgeErrorKind, RepoId};
use notchling_engine::machines::morning::GhIssue;
use notchling_work::bots::publish_verdict::MISSING;
use notchling_work::bots::review_state::Poll;
use notchling_work::bots::templates::VERIFY_HEADS_RECIPE;
use notchling_work::bots::verdict_state::VerdictRow;
use notchling_work::bots::verify::Outcome;
use notchling_work::bots::verify_heads::{
    no_bug_check, no_test_check, repro_check, reproduced, too_many_check,
};
use notchling_work::bots::verify_pass::{changes_a_test, HeadPass};
use notchling_work::bots::BotStore;
use notchling_work::delivery::config::{self, BugRepro};
use notchling_work::delivery::links::linked_issues;
use notchling_work::delivery::tier::Rules;
use notchling_work::github::types::hash_text;
use notchling_work::github::{Error, Etag, GitHub, Page, PollState, Pull, Repo};
use serde_json::{json, Value};
use std::path::Path;
use std::sync::{Arc, OnceLock, Weak};

pub const POLL_KEY: &str = "verifier.heads";
pub const WAIT_KEY: &str = "verifier.heads.wait";
pub const MAX_PER_RUN: usize = 5;
pub const MAX_LINKED: usize = 3;
const LISTED_AT_MOST: usize = 100;
pub const FIRST_WAIT_MS: i64 = 3_600_000;
pub const MAX_WAIT_MS: i64 = 24 * 3_600_000;
const UNSUPPORTED: &str = "the Verifier's forge only posts check runs";

pub trait HeadVerifier: Send + Sync {
    fn verify(&self, target: &Target, number: u64) -> HeadVerdict;

    fn tool(&self) -> Option<String> {
        None
    }
}

impl HeadVerifier for Verifier {
    fn verify(&self, target: &Target, number: u64) -> HeadVerdict {
        self.verify_head(target, number)
    }

    fn tool(&self) -> Option<String> {
        self.judge_pick().map(|(tool, _, _)| tool)
    }
}

pub type BugReproOf = Arc<dyn Fn(&Path) -> BugRepro + Send + Sync>;

pub fn bug_repro_of_folder() -> BugReproOf {
    Arc::new(|folder: &Path| {
        crate::delivery_checks::local_config(folder)
            .map(|config| config.bug_repro)
            .unwrap_or_default()
    })
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Wait {
    pub until: i64,
    pub fails: u32,
    pub why: String,
}

impl Wait {
    pub fn read(store: &BotStore, project: &str) -> Wait {
        let Ok(poll) = store.poll(WAIT_KEY, project) else {
            return Wait::default();
        };
        let value: Value = serde_json::from_str(&poll.state).unwrap_or(Value::Null);
        Wait {
            until: value["until"].as_i64().unwrap_or(0),
            fails: value["fails"]
                .as_u64()
                .and_then(|n| u32::try_from(n).ok())
                .unwrap_or(0),
            why: value["why"].as_str().unwrap_or_default().to_string(),
        }
    }

    fn write(&self, store: &BotStore, project: &str) {
        let poll = Poll {
            etag: None,
            state: json!({"until": self.until, "fails": self.fails, "why": self.why}).to_string(),
        };
        let _ = store.set_poll(WAIT_KEY, project, &poll);
    }

    pub fn after_failure(&self, why: &str, now: i64) -> Wait {
        let fails = self.fails.saturating_add(1);
        let wait = FIRST_WAIT_MS
            .saturating_mul(1i64 << fails.saturating_sub(1).min(5))
            .min(MAX_WAIT_MS);
        Wait {
            until: now.saturating_add(wait),
            fails,
            why: why.to_string(),
        }
    }

    pub fn note(&self) -> String {
        format!(
            "The repro check could not be posted ({}), so the Verifier does not post it again until {}. Its passes are still saved.",
            self.why, self.until
        )
    }
}

pub fn waiting(store: &BotStore, project: &str, now: i64) -> Option<String> {
    let wait = Wait::read(store, project);
    (wait.fails > 0 && wait.until > now).then_some(wait.why)
}

pub struct VerifyHeads {
    github: Arc<dyn GitHub>,
    bug_repro: BugReproOf,
    verifier: OnceLock<Arc<dyn HeadVerifier>>,
    forge: OnceLock<Arc<dyn Forge>>,
}

enum Step {
    Done,
    Again,
    Refused(String),
}

fn unjudged(store: &BotStore, repo: &Repo, pull: &Pull) -> bool {
    store
        .head_pass(&repo.full(), pull.number, &pull.head_sha)
        .is_ok_and(|row| row.is_none_or(|row| row.body != hash_text(pull.body.expose())))
}

impl VerifyHeads {
    pub fn new(github: Arc<dyn GitHub>, bug_repro: BugReproOf) -> Self {
        VerifyHeads {
            github,
            bug_repro,
            verifier: OnceLock::new(),
            forge: OnceLock::new(),
        }
    }

    pub fn bind(&self, verifier: Arc<dyn HeadVerifier>, forge: Arc<dyn Forge>) {
        let _ = self.verifier.set(verifier);
        let _ = self.forge.set(forge);
    }

    fn has_test(&self, target: &Target, pull: &Pull) -> Option<bool> {
        let text = self
            .github
            .file_at(&target.repo, config::FILE, &pull.base_ref)
            .ok()?;
        let rules = Rules::from_text(text.as_deref());
        let diff = self
            .github
            .pull_diff(&target.repo, pull.number, None)
            .ok()?
            .fresh()?;
        let found = changes_a_test(diff.text.expose(), &rules);
        (found || !diff.truncated).then_some(found)
    }

    fn step(
        &self,
        ctx: &RunCtx,
        target: &Target,
        bug: &BugRepro,
        parts: (&dyn HeadVerifier, Option<&dyn Forge>),
        pull: &Pull,
    ) -> Step {
        let (verifier, forge) = parts;
        let full = target.repo.full();
        let body = Some(pull.body.expose());
        let Ok(links) = linked_issues(self.github.as_ref(), &target.repo, pull.number, body) else {
            return Step::Again;
        };
        let label = bug.issue_label.trim();
        let check = bug.check.trim();
        let any_linked = !links.issues.is_empty();
        let too_many = links.more || links.issues.len() > MAX_LINKED;
        let mut bugs: Vec<VerdictRow> = Vec::new();
        let limit = if too_many { 0 } else { MAX_LINKED };
        for number in links.issues.iter().copied().take(limit) {
            let page = match self.github.issue(&target.repo, number, None) {
                Ok(page) => page,
                Err(Error::NotFound) => continue,
                Err(_) => return Step::Again,
            };
            let Some(issue) = page.fresh() else {
                return Step::Again;
            };
            if issue.is_pull_request {
                continue;
            }
            let row = match verifier.verify(target, number) {
                HeadVerdict::Row(row) if row.outcome == Outcome::Failed.as_str() => {
                    return Step::Again;
                }
                HeadVerdict::Row(row) => *row,
                HeadVerdict::Gone => continue,
                HeadVerdict::Busy | HeadVerdict::Failed => return Step::Again,
            };
            if !label.is_empty() && issue.has_label(label) {
                bugs.push(row);
            }
        }
        let tested = if !bugs.is_empty() && reproduced(&bugs) {
            match self.has_test(target, pull) {
                Some(tested) => tested,
                None => return Step::Again,
            }
        } else {
            false
        };
        let (passed, reason) = if too_many {
            (false, "too many linked issues")
        } else if bugs.is_empty() {
            (true, "no bug linked")
        } else if !reproduced(&bugs) {
            (false, "a linked bug is not reproduced")
        } else if !tested {
            (false, "no test file in the change")
        } else {
            (true, "bug reproduced and a test is in the change")
        };
        let kept = ctx.store.put_head_pass(&HeadPass {
            repo: full.clone(),
            pull: pull.number,
            head: pull.head_sha.clone(),
            passed,
            reason: reason.to_string(),
            links: links.issues,
            bugs: bugs.iter().map(|row| row.number).collect(),
            body: hash_text(pull.body.expose()),
            created_ms: ctx.clock.now_ms(),
        });
        if kept.is_err() {
            return Step::Again;
        }
        let Some(forge) = forge.filter(|_| !check.is_empty()) else {
            return Step::Done;
        };
        let run = if too_many {
            too_many_check(check, &pull.head_sha, &ctx.run.id)
        } else if bugs.is_empty() {
            no_bug_check(check, &pull.head_sha, any_linked, &ctx.run.id)
        } else if reproduced(&bugs) && !tested {
            no_test_check(check, &pull.head_sha, &bugs, &ctx.run.id)
        } else {
            repro_check(check, &pull.head_sha, &bugs, &ctx.run.id)
        };
        let Ok(id) = RepoId::from_slug(&full) else {
            return Step::Refused("bad_repo".to_string());
        };
        match forge.post_check_run(&id, &run) {
            Ok(()) => Step::Done,
            Err(error) if error.kind == ForgeErrorKind::Denied => Step::Refused(error.message),
            Err(_) => Step::Again,
        }
    }
}

impl Recipe for VerifyHeads {
    fn name(&self) -> &str {
        VERIFY_HEADS_RECIPE
    }

    fn tool(&self) -> String {
        self.verifier
            .get()
            .and_then(|verifier| verifier.tool())
            .unwrap_or_else(|| crate::bots_digest::TOOL.to_string())
    }

    fn delegated(&self) -> bool {
        true
    }

    fn run(&self, ctx: RunCtx, cancel: CancelToken) -> RecipeOutcome {
        let (Some(verifier), Some(forge)) =
            (self.verifier.get().cloned(), self.forge.get().cloned())
        else {
            return RecipeOutcome::Blocked;
        };
        let project = ctx.instance.project.clone();
        let now = ctx.clock.now_ms();
        let wait = Wait::read(&ctx.store, &project);
        let held = wait.fails > 0 && wait.until > now;
        if held {
            let _ = ctx.store.set_run_note(&ctx.run.id, &wait.note());
        }
        let Ok(Some(mapped)) = ctx.store.project_repo(&project) else {
            return RecipeOutcome::Blocked;
        };
        let Ok(repo) = Repo::parse(&mapped.repo) else {
            return RecipeOutcome::Blocked;
        };
        let target = Target {
            project: project.clone(),
            repo: repo.clone(),
            root: mapped.root.clone(),
        };
        let bug = (self.bug_repro)(Path::new(&mapped.root));
        let Ok(saved) = ctx.store.poll(POLL_KEY, &project) else {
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
        if pulls.len() < LISTED_AT_MOST {
            let open: Vec<u64> = pulls
                .iter()
                .filter(|p| !p.closed)
                .map(|p| p.number)
                .collect();
            let _ = ctx.store.keep_open_head_passes(&repo.full(), &open);
        }
        let mut state = PollState::from_json(&saved.state);
        state.forget_closed(&repo, &pulls);
        let open: Vec<Pull> = pulls.into_iter().filter(|p| !p.closed).collect();
        let mut fresh = state.new_heads(&repo, &open);
        let known: Vec<Pull> = open
            .iter()
            .filter(|pull| fresh.iter().all(|f| f.number != pull.number))
            .filter(|pull| unjudged(&ctx.store, &repo, pull))
            .cloned()
            .collect();
        fresh.extend(known);
        let mut complete = fresh.len() <= MAX_PER_RUN;
        let mut again = false;
        let mut refused = None;
        let persist = |state: &PollState, etag: Option<String>| {
            let poll = Poll {
                etag,
                state: state.to_json(),
            };
            let _ = ctx.store.set_poll(POLL_KEY, &project, &poll);
        };
        for pull in fresh.iter().take(MAX_PER_RUN) {
            if cancel.is_cancelled() {
                persist(&state, saved.etag.clone());
                return RecipeOutcome::Failed;
            }
            let post = (!held && refused.is_none()).then_some(forge.as_ref());
            match self.step(&ctx, &target, &bug, (verifier.as_ref(), post), pull) {
                Step::Again => {
                    complete = false;
                    again = true;
                    continue;
                }
                Step::Done => {}
                Step::Refused(why) => refused = Some(why),
            }
            state.mark(&repo, pull.number, &pull.head_sha);
            persist(&state, saved.etag.clone());
        }
        let etag = if complete {
            fresh_etag
        } else {
            saved.etag.clone()
        };
        persist(&state, etag);
        if let Some(why) = refused {
            let next = wait.after_failure(&why, now);
            next.write(&ctx.store, &project);
            let _ = ctx.store.set_run_note(&ctx.run.id, &next.note());
        } else if wait.fails > 0 && !held {
            Wait::default().write(&ctx.store, &project);
        }
        if again {
            RecipeOutcome::Failed
        } else {
            RecipeOutcome::Pass
        }
    }
}

pub struct PosterForge {
    poster: Weak<Poster>,
}

impl PosterForge {
    pub fn new(poster: &Arc<Poster>) -> PosterForge {
        PosterForge {
            poster: Arc::downgrade(poster),
        }
    }
}

impl Forge for PosterForge {
    fn issues_with_label(&self, _repo: &RepoId, _label: &str) -> Result<Vec<GhIssue>, ForgeError> {
        Err(ForgeError::invalid(UNSUPPORTED))
    }

    fn comment_issue(&self, _repo: &RepoId, _number: i64, _body: &str) -> Result<(), ForgeError> {
        Err(ForgeError::invalid(UNSUPPORTED))
    }

    fn relabel_issue(
        &self,
        _repo: &RepoId,
        _number: i64,
        _add: &[&str],
        _remove: &[&str],
    ) -> Result<(), ForgeError> {
        Err(ForgeError::invalid(UNSUPPORTED))
    }

    fn close_issue(&self, _repo: &RepoId, _number: i64, _comment: &str) -> Result<(), ForgeError> {
        Err(ForgeError::invalid(UNSUPPORTED))
    }

    fn approve_pull(&self, _repo: &RepoId, _number: u64) -> Result<(), ForgeError> {
        Err(ForgeError::invalid(UNSUPPORTED))
    }

    fn merge_pull(&self, _repo: &RepoId, _number: u64, _auto: bool) -> Result<(), ForgeError> {
        Err(ForgeError::invalid(UNSUPPORTED))
    }

    fn post_check_run(&self, repo: &RepoId, run: &CheckRun) -> Result<(), ForgeError> {
        let poster = self
            .poster
            .upgrade()
            .ok_or_else(|| ForgeError::unavailable("Notchling is stopping"))?;
        let repo = Repo::parse(&repo.slug()).map_err(|e| ForgeError::invalid(e.to_string()))?;
        poster.post_check_run(&repo, run).map_err(|failure| {
            let reason = failure.reason().to_string();
            if failure == MISSING || reason.starts_with("no_") {
                ForgeError::denied(reason)
            } else {
                ForgeError::unavailable(reason)
            }
        })
    }
}

#[cfg(test)]
#[path = "verify_heads_tests.rs"]
mod bots_verify_heads_tests;
