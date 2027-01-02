use crate::bots_build_budget::{gate, Gated};
use crate::bots_build_ci::CiRead;
use crate::bots_build_gates::{Diffs, Gate0, Preflights, SpecView};
use crate::bots_build_notices::{BuildNotices, Told};
use crate::bots_build_outside::{BOT_LEVEL, STORE_UNREAD};
use crate::bots_build_ports::{
    Budget, BuildItem, Checks, ModelPick, ProofV1, Publish, StepReview, Write,
};
use crate::bots_dispatch::Why;
use crate::bots_recipe::{CancelToken, Recipe, RecipeOutcome, ReviewWait, RunCtx};
use crate::bots_review::{QUOTA_KIND, REVIEW_DAILY_CAP};
use crate::bots_review_step::on_item;
use notchling_work::bots::build_caps::BUILD_RUN_FAILURES;
use notchling_work::bots::build_state::BuildState;
use notchling_work::bots::grants;
use notchling_work::bots::outputs::{sha_of, NewOutput, OutputQuery, OutputStore, Trust};
use notchling_work::bots::proof::{CheckTest, ProofReview};
use notchling_work::bots::{Actor, BotStore, Detail, ItemEvent, State, StoreError, WorkItem};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

pub const BUG_RECIPE: &str = "build_bug";
pub const FEATURE_RECIPE: &str = "build_feature";
pub const DOCS_RECIPE: &str = "build_docs";
pub use crate::bots_build_reads::{recipe_fits, PROOF_KIND};
pub const RESUME_KIND: &str = "resume";
const CUT_RUNS_GIVEN_BACK: u32 = 3;
const ATTEMPTS_A_ROUND: u32 = 10;
pub(crate) const BUILT_SIZE: &str = "S";
const PROOF_MIME: &str = "application/json";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Flavor {
    Bug,
    Feature,
    Docs,
}

impl Flavor {
    pub fn recipe(self) -> &'static str {
        match self {
            Flavor::Bug => BUG_RECIPE,
            Flavor::Feature => FEATURE_RECIPE,
            Flavor::Docs => DOCS_RECIPE,
        }
    }
}

#[derive(Clone, Debug, Default, serde::Serialize, serde::Deserialize)]
struct Resume {
    feedback: Vec<String>,
    test: Option<CheckTest>,
    #[serde(default)]
    waits: Option<String>,
    #[serde(default)]
    writing: Option<bool>,
    #[serde(default)]
    cut: u32,
    #[serde(default)]
    limited: u32,
    #[serde(default)]
    reviewed: Option<ProofReview>,
    #[serde(default)]
    saves: u32,
    #[serde(default)]
    slow: Option<u32>,
    #[serde(default)]
    large: Option<u32>,
    #[serde(default)]
    round: u32,
}

#[derive(Clone, Debug)]
pub struct BuildPicks {
    pub writer: ModelPick,
    pub step_up: ModelPick,
}

#[derive(Clone, Copy, Debug)]
pub struct BuildTiming {
    pub ci_poll: Duration,
    pub ci_limit: Duration,
}

impl Default for BuildTiming {
    fn default() -> BuildTiming {
        BuildTiming {
            ci_poll: Duration::from_secs(30),
            ci_limit: Duration::from_secs(60 * 60),
        }
    }
}

pub struct BuildParts {
    pub publish: Arc<dyn Publish>,
    pub checks: Arc<dyn Checks>,
    pub write: Arc<dyn Write>,
    pub review: Arc<dyn StepReview>,
    pub budget: Arc<dyn Budget>,
    pub preflight: Arc<dyn Preflights>,
    pub diffs: Arc<dyn Diffs>,
    pub ci: Arc<dyn CiRead>,
    pub notices: Arc<dyn BuildNotices>,
    pub outputs: Arc<OutputStore>,
    pub picks: BuildPicks,
    pub clones: PathBuf,
    pub timing: BuildTiming,
}

pub struct BuildRecipe {
    flavor: Flavor,
    parts: Arc<BuildParts>,
}

impl BuildRecipe {
    pub fn new(flavor: Flavor, parts: Arc<BuildParts>) -> BuildRecipe {
        BuildRecipe { flavor, parts }
    }
}

impl Recipe for BuildRecipe {
    fn name(&self) -> &str {
        self.flavor.recipe()
    }

    fn tool(&self) -> String {
        self.parts.picks.writer.tool.clone()
    }

    fn model(&self) -> &str {
        &self.parts.picks.writer.model
    }

    fn review_wait(&self, store: &BotStore, item: &str, now: i64) -> Option<ReviewWait> {
        let unread = || Some(Err((Why::Store, Why::Store.plain().to_string())));
        let Ok(found) = store.get_item(item) else {
            return unread();
        };
        let found = found?;
        let detail = found.detail.as_deref().and_then(Detail::parse);
        if found.state != State::Review {
            return None;
        }
        if matches!(detail, Some(Detail::Publishing | Detail::Ci)) {
            return Some(Ok(()));
        }
        let capped = review_capped(store, &found.project, now);
        let proof = saved_of::<ProofV1>(store, &self.parts.outputs, item, PROOF_KIND);
        let (Ok(capped), Ok(proof)) = (capped, proof) else {
            return unread();
        };
        if capped {
            return Some(Err((Why::Capped, Why::Capped.plain().to_string())));
        }
        let writer = proof.map_or_else(
            || self.parts.picks.writer.clone(),
            |proof| writer_of(&proof),
        );
        let _job = on_item(&found.project, item);
        let held = self.parts.review.held(&writer);
        Some(held.map_or(Ok(()), |said| Err((Why::LimitReached, said))))
    }

    fn run(&self, ctx: RunCtx, cancel: CancelToken) -> RecipeOutcome {
        let Some(id) = ctx.items().first().cloned() else {
            return RecipeOutcome::Pass;
        };
        match Flow::open(self.flavor, self.parts.clone(), ctx, cancel, &id) {
            Ok(mut flow) => flow.drive(),
            Err(outcome) => outcome,
        }
    }
}

struct Known {
    picks: Option<BuildPicks>,
    repo: Option<String>,
    bs: BuildState,
    round: u32,
    proof: Option<ProofV1>,
    resume: Option<Resume>,
}

fn saved_of<T: serde::de::DeserializeOwned>(
    store: &BotStore,
    outputs: &OutputStore,
    item: &str,
    kind: &str,
) -> Result<Option<T>, StoreError> {
    let rows = store.outputs(&OutputQuery {
        item: Some(item.to_string()),
        kinds: vec![kind.to_string()],
        limit: 50,
        ..OutputQuery::default()
    })?;
    let row = rows.iter().max_by_key(|r| r.n);
    let bytes = row.and_then(|row| outputs.read(&row.sha).ok());
    Ok(bytes.and_then(|bytes| serde_json::from_slice(&bytes).ok()))
}

fn writer_of(proof: &ProofV1) -> ModelPick {
    ModelPick {
        tool: proof.writer.tool.clone(),
        model: proof.writer.model.clone(),
        effort: proof.writer.effort.clone(),
    }
}

fn review_capped(store: &BotStore, project: &str, now: i64) -> Result<bool, StoreError> {
    let who = format!("project:{project}");
    Ok(store.quota_used(&who, QUOTA_KIND, now)? >= REVIEW_DAILY_CAP)
}

pub(crate) enum Next {
    Continue,
    Done(RecipeOutcome),
}

pub(crate) struct Flow {
    pub(crate) flavor: Flavor,
    pub(crate) parts: Arc<BuildParts>,
    pub(crate) picks: BuildPicks,
    pub(crate) ctx: RunCtx,
    pub(crate) cancel: CancelToken,
    pub(crate) id: String,
    pub(crate) repo: String,
    pub(crate) issue: u64,
    pub(crate) spec: SpecView,
    pub(crate) bs: BuildState,
    pub(crate) proof: ProofV1,
    pub(crate) test: Option<CheckTest>,
    pub(crate) feedback: Vec<String>,
    pub(crate) waits: Option<String>,
    pub(crate) writing: Option<bool>,
    pub(crate) reviewed: Option<ProofReview>,
    pub(crate) saves: u32,
    pub(crate) large: Option<u32>,
    pub(crate) round: u32,
    pub(crate) lost: u32,
}

pub(crate) fn empty_proof(id: &str, issue: u64, spec_sha: &str) -> ProofV1 {
    use notchling_work::bots::proof::*;
    ProofV1 {
        item: id.to_string(),
        issue,
        spec: ProofSpec {
            sha256: spec_sha.to_string(),
        },
        base: String::new(),
        head: String::new(),
        commits: Vec::new(),
        repro: None,
        checks: Vec::new(),
        zone: ProofZone {
            result: CheckResult::Pass,
            protected: Vec::new(),
        },
        scope: ProofScope { files: 0, lines: 0 },
        review: ProofReview {
            head: String::new(),
            model: String::new(),
            verdict: ReviewVerdict::Merge,
            rounds: 0,
            findings: FindingCounts { must: 0, should: 0 },
        },
        writer: ProofWriter {
            tool: String::new(),
            model: String::new(),
            effort: String::new(),
            runs: 0,
            step_up: false,
        },
        cost: ProofCost {
            units: 0.0,
            tokens: 0,
        },
        outputs: Vec::new(),
    }
}

impl Flow {
    fn open(
        flavor: Flavor,
        parts: Arc<BuildParts>,
        ctx: RunCtx,
        cancel: CancelToken,
        id: &str,
    ) -> Result<Flow, RecipeOutcome> {
        let Ok(found) = ctx.store.get_item(id) else {
            ctx.keep_reason(STORE_UNREAD);
            return Err(RecipeOutcome::Offline);
        };
        let Some(item) = found else {
            return Err(RecipeOutcome::Pass);
        };
        let Ok(known) = Flow::known(&ctx, &parts, &item) else {
            return Err(park::unread(&ctx, &cancel, &item, &*parts.notices));
        };
        let Some(picks) = known.picks else {
            return Err(RecipeOutcome::Pass);
        };
        let (repo, issue, spec, spec_text) = match Flow::facts(known.repo, &item) {
            Ok(facts) => facts,
            Err(reason) => {
                let asked = ctx.store.apply_by(
                    id,
                    ItemEvent::Question,
                    ctx.clock.now_ms(),
                    Some(&ctx.run.id),
                    &Actor::by(&ctx.instance.bot).detail(reason),
                );
                if asked.is_ok() {
                    parts.notices.told(&item, Told::Blocked);
                }
                return Err(RecipeOutcome::Blocked);
            }
        };
        let spec_sha = sha_of(spec_text.as_bytes());
        let mut flow = Flow {
            flavor,
            parts,
            picks,
            ctx,
            cancel,
            id: id.to_string(),
            repo,
            issue,
            spec,
            bs: known.bs,
            proof: known
                .proof
                .unwrap_or_else(|| empty_proof(id, issue, &spec_sha)),
            test: None,
            feedback: Vec::new(),
            waits: None,
            writing: None,
            reviewed: None,
            saves: 0,
            large: None,
            round: known.round,
            lost: 0,
        };
        if let Some(saved) = known.resume {
            flow.feedback = saved.feedback;
            flow.test = saved.test;
            if saved.round == flow.round {
                flow.writing = saved.writing;
                flow.waits = saved.waits;
                flow.bs.cut = flow.bs.cut.max(saved.cut);
                flow.bs.limited = flow.bs.limited.max(saved.limited);
            }
            flow.reviewed = saved.reviewed;
            flow.saves = saved.saves;
            flow.bs.slow = flow.bs.slow.max(saved.slow);
            flow.large = saved.large;
        }
        flow.take_back_a_cut_run();
        Ok(flow)
    }

    fn known(ctx: &RunCtx, parts: &BuildParts, item: &WorkItem) -> Result<Known, StoreError> {
        let (store, id) = (&ctx.store, item.id.as_str());
        Ok(Known {
            picks: Flow::picks_of(ctx, parts)?,
            repo: store.project_repo(&item.project)?.map(|found| found.repo),
            bs: store.build_state(id)?,
            round: store.times_queued_again(id)?,
            proof: saved_of(store, &parts.outputs, id, PROOF_KIND)?,
            resume: saved_of(store, &parts.outputs, id, RESUME_KIND)?,
        })
    }

    fn facts(
        repo: Option<String>,
        item: &WorkItem,
    ) -> Result<(String, u64, SpecView, String), &'static str> {
        let repo = repo.ok_or("no_repo")?;
        let issue = item
            .issue
            .and_then(|n| u64::try_from(n).ok())
            .ok_or("no_issue")?;
        let text = item.spec.clone().unwrap_or_default();
        let spec = SpecView::parse(&text).ok_or("bad_spec")?;
        Ok((repo, issue, spec, text))
    }

    fn picks_of(ctx: &RunCtx, parts: &BuildParts) -> Result<Option<BuildPicks>, StoreError> {
        let found =
            ctx.store
                .grant_powers(&ctx.instance.bot, &ctx.instance.project, ctx.clock.now_ms())?;
        let Some(found) = found else {
            return Ok(Some(parts.picks.clone()));
        };
        let powers = found.powers;
        let runs = grants::covers(&powers) && grants::runnable(&powers);
        Ok(runs.then_some(BuildPicks {
            writer: powers.writer,
            step_up: powers.step_up,
        }))
    }

    pub(crate) fn save_resume(&mut self) -> bool {
        if self.cancel.is_cancelled() {
            return false;
        }
        self.saves = self.saves.wrapping_add(1);
        let resume = Resume {
            feedback: self.feedback.clone(),
            test: self.test.clone(),
            waits: self.waits.clone(),
            writing: self.writing,
            cut: self.bs.cut,
            limited: self.bs.limited,
            reviewed: self.reviewed.clone(),
            saves: self.saves,
            slow: self.bs.slow,
            large: self.large,
            round: self.round,
        };
        let Ok(bytes) = serde_json::to_vec(&resume) else {
            return false;
        };
        let new = NewOutput {
            kind: RESUME_KIND,
            mime: PROOF_MIME,
            run: &self.ctx.run.id,
            item: Some(&self.id),
            bot: &self.ctx.instance.bot,
            project: &self.ctx.instance.project,
            trust: Trust::Code,
            created_ms: self.ctx.clock.now_ms(),
        };
        let saved = self.parts.outputs.put(&self.ctx.store, &new, &bytes);
        if saved.is_err() {
            self.ctx.keep_reason("resume_save");
        }
        saved.is_ok()
    }

    pub(crate) fn save_proof(&self) {
        if self.cancel.is_cancelled() {
            return;
        }
        let Ok(bytes) = serde_json::to_vec(&self.proof) else {
            return;
        };
        let new = NewOutput {
            kind: PROOF_KIND,
            mime: PROOF_MIME,
            run: &self.ctx.run.id,
            item: Some(&self.id),
            bot: &self.ctx.instance.bot,
            project: &self.ctx.instance.project,
            trust: Trust::Code,
            created_ms: self.ctx.clock.now_ms(),
        };
        let saved = self.parts.outputs.put(&self.ctx.store, &new, &bytes);
        if saved.is_err() {
            self.ctx.keep_reason("proof_save");
        }
    }

    pub(crate) fn save(&mut self) -> bool {
        if self.cancel.is_cancelled() {
            return false;
        }
        let saved = self.ctx.store.save_build_state(&self.id, &self.bs);
        if saved.is_err() {
            self.ctx.keep_reason("state_save");
        }
        self.save_resume();
        saved.is_ok()
    }

    pub(crate) fn build_item(&self) -> BuildItem {
        BuildItem {
            organization: self.ctx.instance.organization.clone(),
            project: self.ctx.instance.project.clone(),
            item: self.id.clone(),
            run: Some(self.ctx.run.id.clone()),
        }
    }

    pub(crate) fn item(&self) -> Option<WorkItem> {
        self.ctx.store.get_item(&self.id).ok().flatten()
    }

    fn read_item(&self) -> Result<Option<WorkItem>, RecipeOutcome> {
        self.ctx.store.get_item(&self.id).map_err(|_| {
            self.ctx.keep_reason(STORE_UNREAD);
            RecipeOutcome::Offline
        })
    }

    pub(crate) fn apply(&self, event: ItemEvent) -> bool {
        self.apply_as(event, &Actor::by(&self.ctx.instance.bot))
    }

    fn apply_as(&self, event: ItemEvent, by: &Actor) -> bool {
        let now = self.ctx.clock.now_ms();
        let run = Some(self.ctx.run.id.as_str());
        !self.cancel.is_cancelled()
            && self
                .ctx
                .store
                .apply_by(&self.id, event, now, run, by)
                .is_ok()
    }

    pub(crate) fn step(&mut self, detail: Detail) {
        self.succeeded();
        self.save_resume();
        self.apply(ItemEvent::Step(detail));
    }

    pub(crate) fn attempt(&self) -> u32 {
        self.round * ATTEMPTS_A_ROUND + self.bs.writer_runs + self.bs.step_ups
    }

    fn asked(&self, item: &WorkItem) -> Gate0 {
        self.parts.preflight.check(item, &self.repo, self.issue)
    }

    fn g0(&mut self, item: &WorkItem) -> Option<Next> {
        match self.asked(item) {
            Gate0::Ready => None,
            Gate0::Outside(reason) => Some(self.not_done(reason)),
            Gate0::Failed => Some(self.not_done("github_read")),
            Gate0::Refused(reason) => {
                let event = if reason.closes() {
                    ItemEvent::Closed
                } else {
                    ItemEvent::Question
                };
                let by = Actor::by(&self.ctx.instance.bot).detail(reason.code());
                if self.apply_as(event, &by) && !reason.closes() {
                    let told = if reason.edited() {
                        Told::Edited
                    } else {
                        Told::Blocked
                    };
                    self.parts.notices.told(item, told);
                }
                Some(Next::Done(RecipeOutcome::Blocked))
            }
        }
    }

    pub(crate) fn needs_you(&self, detail: Detail) -> Next {
        if self.apply(ItemEvent::NeedsYou(detail)) {
            self.parts.review.handed_over(&self.build_item());
            if let Some(item) = self.item() {
                self.parts.notices.told(&item, Told::Waiting(detail));
            }
        }
        Next::Done(RecipeOutcome::Blocked)
    }

    fn landed(&mut self, state: State) -> Option<Next> {
        let pr = self.bs.pr.filter(|_| self.round > 0)?;
        let pr = u64::try_from(pr).ok()?;
        match self.parts.preflight.merged(&self.repo, pr) {
            Ok(false) => None,
            Ok(true) => {
                let built = state != State::Building || self.apply(ItemEvent::BuildPassed);
                Some(Next::Done(if built && self.apply(ItemEvent::Merged) {
                    RecipeOutcome::Pass
                } else {
                    RecipeOutcome::Failed
                }))
            }
            Err(reason) => Some(self.not_done(reason)),
        }
    }

    pub(crate) fn may_act(&self) -> Result<(), &'static str> {
        if self.cancel.is_cancelled() {
            return Err("stopped");
        }
        let (bot, project) = (&self.ctx.instance.bot, &self.ctx.instance.project);
        let recipe = &self.ctx.trigger.recipe;
        match self.ctx.store.level_allows(bot, project, recipe) {
            Ok(true) => Ok(()),
            Ok(false) => Err(BOT_LEVEL),
            Err(_) => Err(STORE_UNREAD),
        }
    }

    fn held_back(&mut self) -> Option<RecipeOutcome> {
        let reason = self.may_act().err()?;
        match self.not_done(reason) {
            Next::Done(out) => Some(out),
            Next::Continue => Some(RecipeOutcome::Offline),
        }
    }

    pub(crate) fn drive(&mut self) -> RecipeOutcome {
        if let Some(out) = self.held_back() {
            return out;
        }
        let first = match self.read_item() {
            Ok(Some(first)) => first,
            Ok(None) => return RecipeOutcome::Pass,
            Err(unread) => return unread,
        };
        if matches!(first.state, State::Building | State::Review) {
            let Ok(attempts) = self.ctx.store.build_attempts(&self.id) else {
                return match self.not_done(STORE_UNREAD) {
                    Next::Done(out) => out,
                    Next::Continue => RecipeOutcome::Offline,
                };
            };
            if attempts.failed >= BUILD_RUN_FAILURES {
                return match self.stuck() {
                    Next::Done(out) => out,
                    Next::Continue => RecipeOutcome::Blocked,
                };
            }
            if let Some(Next::Done(out)) = self.g0(&first) {
                return out;
            }
            if let Some(Next::Done(out)) = self.landed(first.state) {
                return out;
            }
            if self.spec.size != BUILT_SIZE {
                return match self.needs_you(Detail::TooBig) {
                    Next::Done(out) => out,
                    Next::Continue => RecipeOutcome::Blocked,
                };
            }
        }
        loop {
            if let Some(out) = self.held_back() {
                return out;
            }
            let item = match self.read_item() {
                Ok(Some(item)) => item,
                Ok(None) => return RecipeOutcome::Failed,
                Err(unread) => return unread,
            };
            let next = match item.state {
                State::Building => self.building(&item),
                State::Review => self.reviewing(&item),
                _ => Next::Done(RecipeOutcome::Pass),
            };
            if let Next::Done(out) = next {
                return out;
            }
        }
    }

    fn building(&mut self, item: &WorkItem) -> Next {
        let cursor = item.detail.as_deref().and_then(Detail::parse);
        match cursor {
            Some(Detail::CheckingRepro) => self.check_repro(),
            Some(Detail::Checking) => self.check_full(),
            Some(mode @ (Detail::Fixing | Detail::StepUp)) => self.write_round(item, mode),
            _ => self.write_round(item, Detail::Writing),
        }
    }

    pub(crate) fn gated(&mut self, item: &WorkItem, pick: &ModelPick) -> Option<Next> {
        let told = (self.knows(Detail::Budget), &*self.parts.notices);
        match gate(
            (&self.ctx, &self.cancel),
            item,
            &*self.parts.budget,
            pick,
            told,
        ) {
            Gated::Go { week_share } => {
                self.bs.week_share = Some(week_share);
                None
            }
            Gated::Parked => {
                self.remember(Detail::Budget);
                Some(Next::Done(RecipeOutcome::Pass))
            }
            Gated::Unread => Some(self.not_done(STORE_UNREAD)),
            Gated::Failed => Some(Next::Done(RecipeOutcome::Failed)),
        }
    }
}

#[path = "build_park.rs"]
mod park;
#[path = "build_steps.rs"]
mod steps;
#[cfg(all(test, target_os = "macos"))]
pub(crate) use steps::{check_manifest, checks_for, main_check};

#[cfg(test)]
#[path = "build_tests.rs"]
mod tests;
