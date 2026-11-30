use crate::bots_build::{BuildParts, BuildPicks, BuildRecipe, BuildTiming, Flavor};
use crate::bots_build_budget_real::RealBudget;
use crate::bots_build_ci::GithubCi;
use crate::bots_build_gates::{GitDiffs, GithubPreflight};
use crate::bots_build_notices::BuildNotices;
use crate::bots_build_ports::{BuildFailure, CheckRequest, Checks, ChecksResult, Publish};
use crate::bots_build_week::BotUsage;
use crate::bots_build_write::{BuildTrees, FencedWriter};
use crate::bots_commit::BotCommits;
use crate::bots_plan_session::{FenceDir, PlanSession};
use crate::bots_ports::{Clock, LimitsGate};
use crate::bots_recipe::{CancelToken, Recipes};
use crate::bots_review_ports::Delegate;
use crate::bots_review_step::StepReviewer;
use notchling_engine::bots::grants::step_up_pick;
use notchling_engine::bots::outputs::OutputStore;
use notchling_engine::bots::BotStore;
use notchling_engine::consent::BotModelPick;
use notchling_engine::github::GitHub;
use std::path::PathBuf;
use std::sync::Arc;

pub struct NoChecks;

impl Checks for NoChecks {
    fn check(&self, _request: CheckRequest) -> Result<ChecksResult, BuildFailure> {
        Ok(ChecksResult::NoMachine)
    }
}

#[derive(Clone)]
pub struct BuildEdges {
    pub store: Arc<BotStore>,
    pub outputs: Arc<OutputStore>,
    pub github: Arc<dyn GitHub>,
    pub publish: Arc<dyn Publish>,
    pub checks: Arc<dyn Checks>,
    pub commits: Arc<dyn BotCommits>,
    pub trees: Arc<dyn BuildTrees>,
    pub session: Arc<dyn PlanSession>,
    pub fences: Arc<FenceDir>,
    pub delegate: Arc<dyn Delegate>,
    pub limits: Arc<dyn LimitsGate>,
    pub usage: Arc<dyn BotUsage>,
    pub notices: Arc<dyn BuildNotices>,
    pub clock: Arc<dyn Clock>,
    pub hook_command: String,
    pub clones: PathBuf,
    pub timing: BuildTiming,
}

pub fn writer_default() -> BotModelPick {
    BotModelPick {
        tool: "claude".to_string(),
        model: "sonnet".to_string(),
        effort: "high".to_string(),
    }
}

pub fn parts(edges: BuildEdges) -> Arc<BuildParts> {
    let write = FencedWriter::new(
        edges.store.clone(),
        edges.trees,
        edges.commits,
        edges.session,
        edges.fences,
        edges.clock.clone(),
        edges.hook_command,
    );
    let review = StepReviewer::new(
        edges.delegate,
        edges.store,
        edges.outputs.clone(),
        edges.clock,
        CancelToken::new(),
    );
    Arc::new(BuildParts {
        publish: edges.publish,
        checks: edges.checks,
        write: Arc::new(write),
        review: Arc::new(review),
        budget: Arc::new(RealBudget::with_usage(edges.limits, edges.usage)),
        preflight: Arc::new(GithubPreflight(edges.github.clone())),
        diffs: Arc::new(GitDiffs),
        ci: Arc::new(GithubCi(edges.github)),
        notices: edges.notices,
        outputs: edges.outputs,
        picks: BuildPicks {
            writer: writer_default(),
            step_up: step_up_pick(),
        },
        clones: edges.clones,
        timing: edges.timing,
    })
}

pub fn with_builders(recipes: Recipes, parts: &Arc<BuildParts>) -> Recipes {
    [Flavor::Bug, Flavor::Feature, Flavor::Docs]
        .into_iter()
        .fold(recipes, |recipes, flavor| {
            recipes.with(Arc::new(BuildRecipe::new(flavor, parts.clone())))
        })
}

#[cfg(test)]
#[path = "bots_build_wire_tests.rs"]
mod tests;

#[cfg(all(test, unix))]
#[path = "bots_build_flow_tests.rs"]
mod flow_tests;
