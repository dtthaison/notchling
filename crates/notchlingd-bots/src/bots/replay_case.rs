use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use notchling_work::bots::build_state::{build_run_key, BuildState};
use notchling_work::bots::outputs::{OutputQuery, OutputStore};
use notchling_work::bots::replay::{gates_of, CaseKind, CaseResult, Gates, ReplayCase, ReplaySet};
use notchling_work::bots::review_state::ProjectRepo;
use notchling_work::bots::templates;
use notchling_work::bots::{
    BotStore, CatchUp, Overlap, Run, State, Trigger, TriggerKind, WorkItem,
};

use crate::bots_bind::Bindings;
use crate::bots_build::{BuildParts, BuildPicks, BuildRecipe, BuildTiming, Flavor, PROOF_KIND};
use crate::bots_build_ci::{Ci, CiRead};
use crate::bots_build_gates::{Diffs, Gate0, Preflights};
use crate::bots_build_notices::NoBuildNotices;
use crate::bots_build_ports::{
    Budget, BuildFailure, Checks, Publish, PublishAction, PublishRequest, PublishResult,
    StepReview, Write,
};
use crate::bots_ports::Clock;
use crate::bots_recipe::{CancelToken, Recipe, RecipeOutcome, RunCtx};

const FIRST_NUMBER: u64 = 900_000;

pub type Bind = Arc<
    dyn Fn(&Arc<BotStore>, &Arc<OutputStore>) -> (Arc<dyn Write>, Arc<dyn StepReview>)
        + Send
        + Sync,
>;

pub struct ReplayPorts {
    pub write: Arc<dyn Write>,
    pub checks: Arc<dyn Checks>,
    pub review: Arc<dyn StepReview>,
    pub budget: Arc<dyn Budget>,
    pub diffs: Arc<dyn Diffs>,
    pub picks: BuildPicks,
    pub clones: PathBuf,
    pub root: PathBuf,
    pub case_limit: Duration,
    pub bind: Option<Bind>,
    pub trees: Option<PathBuf>,
}

#[derive(Default)]
pub struct Recorder {
    seen: Mutex<Vec<String>>,
}

impl Recorder {
    pub fn names(&self) -> Vec<String> {
        self.seen.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }
}

fn name_of(action: &PublishAction) -> String {
    match action {
        PublishAction::Push { .. } => "push".to_string(),
        PublishAction::DraftPr { .. } => "draft_pr".to_string(),
        PublishAction::Ready { .. } => "ready".to_string(),
        PublishAction::Issue { .. } => "issue".to_string(),
        PublishAction::Child { .. } => "child".to_string(),
        PublishAction::Label { label, .. } => format!("label:{label}"),
        PublishAction::Unlabel { label, .. } => format!("unlabel:{label}"),
        PublishAction::Comment { .. } => "comment".to_string(),
    }
}

impl Publish for Recorder {
    fn publish(&self, request: PublishRequest) -> Result<PublishResult, BuildFailure> {
        let mut seen = self.seen.lock().unwrap_or_else(|e| e.into_inner());
        seen.push(name_of(&request.action));
        let number = FIRST_NUMBER + seen.len() as u64;
        let sha = match &request.action {
            PublishAction::Push { sha, .. } => Some(sha.clone()),
            _ => None,
        };
        Ok(PublishResult {
            sha,
            number: Some(number),
            url: None,
        })
    }
}

struct Open;

impl Preflights for Open {
    fn check(&self, _item: &WorkItem, _repo: &str, _number: u64) -> Gate0 {
        Gate0::Ready
    }
}

struct Green;

impl CiRead for Green {
    fn ci(&self, _repo: &str, _sha: &str) -> Result<Ci, BuildFailure> {
        Ok(Ci::Green)
    }
}

pub struct CaseEnv<'a> {
    pub dir: &'a Path,
    pub organization: &'a str,
    pub set: &'a ReplaySet,
    pub ports: &'a ReplayPorts,
    pub clock: Arc<dyn Clock>,
}

fn flavor_of(kind: CaseKind) -> (Flavor, &'static str) {
    match kind {
        CaseKind::Bug => (Flavor::Bug, "bug"),
        CaseKind::Feature => (Flavor::Feature, "feature"),
        CaseKind::Docs => (Flavor::Docs, "docs"),
    }
}

fn failed(case: &ReplayCase, detail: &str, ms: i64) -> CaseResult {
    CaseResult {
        issue: case.issue,
        title: case.title.clone(),
        kind: case.kind,
        outcome: "failed".to_string(),
        state: String::new(),
        detail: Some(detail.to_string()),
        gates: Gates::failed(),
        files: 0,
        lines: 0,
        size: size_of(case),
        fix_files: case.fix_files,
        fix_lines: case.fix_lines,
        verdict: "none".to_string(),
        rounds: 0,
        units: 0.0,
        tokens: 0,
        blocked: Vec::new(),
        ms,
        passed: false,
    }
}

fn size_of(case: &ReplayCase) -> String {
    case.spec
        .get("size")
        .and_then(|s| s.as_str())
        .unwrap_or_default()
        .to_string()
}

fn outcome_of(out: RecipeOutcome, timed_out: bool) -> &'static str {
    if timed_out {
        return "timeout";
    }
    match out {
        RecipeOutcome::Pass => "pass",
        RecipeOutcome::Blocked => "blocked",
        _ => "failed",
    }
}

pub fn run_case(env: &CaseEnv<'_>, case: &ReplayCase, n: u32) -> CaseResult {
    let started = env.clock.now_ms();
    let elapsed = || env.clock.now_ms() - started;
    let _ = std::fs::remove_dir_all(env.dir);
    if std::fs::create_dir_all(env.dir).is_err() {
        return failed(case, "workdir", elapsed());
    }
    let store = match BotStore::open(env.dir) {
        Ok(store) => Arc::new(store),
        Err(_) => return failed(case, "store", elapsed()),
    };
    let id = format!("replay-{}", case.issue);
    let (flavor, kind) = flavor_of(case.kind);
    let project = &env.set.project;
    let seeded = store
        .set_project_repo(&ProjectRepo {
            project: project.clone(),
            repo: env.set.repo.clone(),
            root: env.ports.root.to_string_lossy().into_owned(),
            trusted: Vec::new(),
        })
        .is_ok();
    let mut item = WorkItem::new(&id, project, kind, &case.title, started);
    item.state = State::Building;
    item.organization = env.organization.to_string();
    item.issue = i64::try_from(case.issue).ok();
    item.spec = Some(case.spec_text());
    item.pinned_sha = Some(case.base.clone());
    let base = BuildState {
        base_sha: Some(case.base.clone()),
        ..BuildState::default()
    };
    if !seeded || store.insert_item(&item).is_err() || store.save_build_state(&id, &base).is_err() {
        return failed(case, "store", elapsed());
    }
    let Some((instance, _)) = templates::find("maintainer")
        .map(|t| t.instances(project, env.organization, &["builder".to_string()]))
        .and_then(|v| v.into_iter().next())
    else {
        return failed(case, "template", elapsed());
    };
    let trigger = Trigger {
        id: format!("{project}:builder:{}:replay", flavor.recipe()),
        bot: "builder".to_string(),
        project: project.clone(),
        kind: TriggerKind::Event {
            name: "item.state:building".to_string(),
        },
        recipe: flavor.recipe().to_string(),
        active_hours: None,
        overlap: Overlap::Skip,
        catch_up: CatchUp::Merge,
        budget_share: 50,
        on: true,
        since: 0,
    };
    let run = Run {
        id: format!("replay-run-{}-{n}", case.issue),
        item: Some(id.clone()),
        trigger: None,
        machine: "replay".to_string(),
        tool: env.ports.picks.writer.tool.clone(),
        model: env.ports.picks.writer.model.clone(),
        idem_key: build_run_key(&id, i64::from(n)),
        started,
        ended: None,
        outcome: None,
    };
    if store.upsert_instance(&instance).is_err() || store.start_run(&run).is_err() {
        return failed(case, "store", elapsed());
    }
    let recorder = Arc::new(Recorder::default());
    let outputs = Arc::new(OutputStore::new(&env.dir.join("data")));
    let (write, review) = match &env.ports.bind {
        Some(bind) => bind(&store, &outputs),
        None => (env.ports.write.clone(), env.ports.review.clone()),
    };
    let parts = Arc::new(BuildParts {
        publish: recorder.clone(),
        checks: env.ports.checks.clone(),
        write,
        review,
        budget: env.ports.budget.clone(),
        preflight: Arc::new(Open),
        diffs: env.ports.diffs.clone(),
        ci: Arc::new(Green),
        notices: Arc::new(NoBuildNotices),
        outputs: outputs.clone(),
        picks: env.ports.picks.clone(),
        clones: env.ports.clones.clone(),
        timing: BuildTiming {
            ci_poll: Duration::from_millis(1),
            ci_limit: Duration::from_secs(1),
        },
    });
    let ctx = RunCtx {
        run,
        trigger,
        instance,
        store: store.clone(),
        clock: env.clock.clone(),
        held: Arc::new(Mutex::new(vec![id.clone()])),
        bound: Bindings::default(),
    };
    let cancel = CancelToken::new();
    let (done, wait) = mpsc::channel::<()>();
    let timer = cancel.clone();
    let limit = env.ports.case_limit;
    let late = Arc::new(AtomicBool::new(false));
    let marked = late.clone();
    std::thread::spawn(move || {
        if matches!(wait.recv_timeout(limit), Err(RecvTimeoutError::Timeout)) {
            marked.store(true, Ordering::SeqCst);
            timer.cancel();
        }
    });
    let out = BuildRecipe::new(flavor, parts).run(ctx, cancel);
    drop(done);
    let timed_out = late.load(Ordering::SeqCst);
    let final_item = store.get_item(&id).ok().flatten();
    let proof = saved_proof(&store, &outputs, &id);
    let gates = proof
        .as_ref()
        .map_or_else(Gates::failed, |p| gates_of(case.kind, p));
    let outcome = outcome_of(out, timed_out);
    let verdict = proof.as_ref().map_or("none".to_string(), |p| {
        if p.review.model.is_empty() {
            "none".to_string()
        } else {
            serde_json::to_value(p.review.verdict)
                .ok()
                .and_then(|v| v.as_str().map(str::to_string))
                .unwrap_or_default()
        }
    });
    let blocked = recorder.names();
    CaseResult {
        issue: case.issue,
        title: case.title.clone(),
        kind: case.kind,
        outcome: outcome.to_string(),
        state: final_item
            .as_ref()
            .map(|i| i.state.shown().to_string())
            .unwrap_or_default(),
        detail: final_item.and_then(|i| i.detail),
        passed: outcome == "pass" && gates.all_hold() && verdict == "merge",
        gates,
        files: proof.as_ref().map_or(0, |p| p.scope.files),
        lines: proof.as_ref().map_or(0, |p| p.scope.lines),
        size: size_of(case),
        fix_files: case.fix_files,
        fix_lines: case.fix_lines,
        verdict,
        rounds: proof.as_ref().map_or(0, |p| p.review.rounds),
        units: proof.as_ref().map_or(0.0, |p| p.cost.units),
        tokens: proof.as_ref().map_or(0, |p| p.cost.tokens),
        blocked,
        ms: elapsed(),
    }
}

fn saved_proof(
    store: &BotStore,
    outputs: &OutputStore,
    id: &str,
) -> Option<notchling_work::bots::proof::ProofV1> {
    let rows = store
        .outputs(&OutputQuery {
            item: Some(id.to_string()),
            kinds: vec![PROOF_KIND.to_string()],
            limit: 50,
            ..OutputQuery::default()
        })
        .ok()?;
    let row = rows.iter().max_by_key(|r| r.n)?;
    serde_json::from_slice(&outputs.read(&row.sha).ok()?).ok()
}
