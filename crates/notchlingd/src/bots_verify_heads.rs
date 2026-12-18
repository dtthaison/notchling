use crate::bots_recipe::{CancelToken, Recipe, RecipeOutcome, RunCtx};
use crate::bots_verify::{Target, Verifier};
use notchling_engine::bots::review_state::Poll;
use notchling_engine::bots::templates::VERIFY_HEADS_RECIPE;
use notchling_engine::bots::verdict_state::VerdictRow;
use notchling_engine::bots::verify_heads::repro_check;
use notchling_engine::delivery::config::BugRepro;
use notchling_engine::forge::{CheckRun, Forge, ForgeError, RepoId};
use notchling_engine::github::{Etag, GitHub, Page, PollState, Pull, Repo};
use notchling_engine::machines::runner::Runner;
use std::path::Path;
use std::sync::{Arc, OnceLock};

pub const POLL_KEY: &str = "verifier.heads";
pub const TOOL: &str = "agy";
pub const MAX_PER_RUN: usize = 5;
pub const MAX_LINKED: usize = 3;
const FORGE_SECS: u64 = 60;

pub trait HeadVerifier: Send + Sync {
    fn verify(&self, target: &Target, number: u64) -> Option<VerdictRow>;
}

impl HeadVerifier for Verifier {
    fn verify(&self, target: &Target, number: u64) -> Option<VerdictRow> {
        self.verify_one(target, number).ok()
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

pub struct VerifyHeads {
    github: Arc<dyn GitHub>,
    forge: Arc<dyn Forge>,
    bug_repro: BugReproOf,
    verifier: OnceLock<Arc<dyn HeadVerifier>>,
}

enum Step {
    Done,
    Again,
}

impl VerifyHeads {
    pub fn new(github: Arc<dyn GitHub>, forge: Arc<dyn Forge>, bug_repro: BugReproOf) -> Self {
        VerifyHeads {
            github,
            forge,
            bug_repro,
            verifier: OnceLock::new(),
        }
    }

    pub fn bind_verifier(&self, verifier: Arc<dyn HeadVerifier>) {
        let _ = self.verifier.set(verifier);
    }

    fn step(
        &self,
        ctx: &RunCtx,
        target: &Target,
        bug: &BugRepro,
        verifier: &dyn HeadVerifier,
        pull: &Pull,
    ) -> Step {
        let Ok(linked) = self.github.pull_closing(&target.repo, pull.number) else {
            return Step::Again;
        };
        let label = bug.issue_label.trim();
        let check = bug.check.trim();
        let mut bugs: Vec<VerdictRow> = Vec::new();
        for number in linked.into_iter().take(MAX_LINKED) {
            let Ok(page) = self.github.issue(&target.repo, number, None) else {
                return Step::Again;
            };
            let Some(issue) = page.fresh() else {
                return Step::Again;
            };
            let Some(row) = verifier.verify(target, number) else {
                return Step::Again;
            };
            if !label.is_empty() && !check.is_empty() && issue.has_label(label) {
                bugs.push(row);
            }
        }
        if bugs.is_empty() {
            return Step::Done;
        }
        let run = repro_check(check, &pull.head_sha, &bugs, &ctx.run.id);
        match self.post(&target.repo, &run) {
            Ok(()) => Step::Done,
            Err(_) => Step::Again,
        }
    }

    fn post(&self, repo: &Repo, run: &CheckRun) -> Result<(), ForgeError> {
        let id = RepoId::from_slug(&repo.full())?;
        self.forge.post_check_run(&id, run)
    }
}

impl Recipe for VerifyHeads {
    fn name(&self) -> &str {
        VERIFY_HEADS_RECIPE
    }

    fn tool(&self) -> String {
        TOOL.to_string()
    }

    fn run(&self, ctx: RunCtx, cancel: CancelToken) -> RecipeOutcome {
        let Some(verifier) = self.verifier.get().cloned() else {
            return RecipeOutcome::Blocked;
        };
        let project = ctx.instance.project.clone();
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
        let mut state = PollState::from_json(&saved.state);
        state.forget_closed(&repo, &pulls);
        let open: Vec<Pull> = pulls.into_iter().filter(|p| !p.closed).collect();
        let fresh = state.new_heads(&repo, &open);
        let mut complete = fresh.len() <= MAX_PER_RUN;
        let mut again = false;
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
            match self.step(&ctx, &target, &bug, verifier.as_ref(), pull) {
                Step::Done => {
                    state.mark(&repo, pull.number, &pull.head_sha);
                    persist(&state, saved.etag.clone());
                }
                Step::Again => {
                    complete = false;
                    again = true;
                }
            }
        }
        let etag = if complete {
            fresh_etag
        } else {
            saved.etag.clone()
        };
        persist(&state, etag);
        if again {
            RecipeOutcome::Failed
        } else {
            RecipeOutcome::Pass
        }
    }
}

pub struct RunnerForge {
    runner: Arc<dyn Runner>,
}

impl RunnerForge {
    pub fn new(runner: Arc<dyn Runner>) -> RunnerForge {
        RunnerForge { runner }
    }

    fn cli(&self) -> notchling_engine::forge::github::CliForge<'_> {
        notchling_engine::forge::default_over_runner(self.runner.as_ref(), FORGE_SECS)
    }
}

impl Forge for RunnerForge {
    fn issues_with_label(
        &self,
        repo: &RepoId,
        label: &str,
    ) -> Result<Vec<notchling_engine::machines::morning::GhIssue>, ForgeError> {
        self.cli().issues_with_label(repo, label)
    }

    fn comment_issue(&self, repo: &RepoId, number: i64, body: &str) -> Result<(), ForgeError> {
        self.cli().comment_issue(repo, number, body)
    }

    fn relabel_issue(
        &self,
        repo: &RepoId,
        number: i64,
        add: &[&str],
        remove: &[&str],
    ) -> Result<(), ForgeError> {
        self.cli().relabel_issue(repo, number, add, remove)
    }

    fn close_issue(&self, repo: &RepoId, number: i64, comment: &str) -> Result<(), ForgeError> {
        self.cli().close_issue(repo, number, comment)
    }

    fn post_check_run(&self, repo: &RepoId, run: &CheckRun) -> Result<(), ForgeError> {
        self.cli().post_check_run(repo, run)
    }
}

#[cfg(test)]
#[path = "bots_verify_heads_tests.rs"]
mod bots_verify_heads_tests;
