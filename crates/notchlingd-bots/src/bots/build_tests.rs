use super::{BuildParts, BuildPicks, BuildRecipe, BuildTiming, Flavor};
use crate::bots_bind::Bindings;
use crate::bots_build_ci::{Ci, FakeCi};
use crate::bots_build_fakes::BuildFakes;
use crate::bots_build_gates::{DiffStat, FakeDiffs, FakePreflight, Gate0};
use crate::bots_build_notices::{FakeBuildNotices, Told};
use crate::bots_build_ports::*;
use crate::bots_ports::FakeClock;
use crate::bots_recipe::{CancelToken, Recipe, RecipeOutcome, RunCtx};
use notchling_work::bots::build_state::build_run_key;
use notchling_work::bots::outputs::{sha_of, OutputStore};
use notchling_work::bots::preflight::Reason;
use notchling_work::bots::proof::{CommitRole, FindingCounts, ProofCommit, Repro, ReviewVerdict};
use notchling_work::bots::review_state::ProjectRepo;
use notchling_work::bots::templates;
use notchling_work::bots::{
    Ask, BotStore, CatchUp, Detail, Instance, ItemEvent, Overlap, Resume, Run, State, Trigger,
    TriggerKind, WorkItem,
};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

const ITEM: &str = "w-1";
const DOCS_SPEC: &str =
    r#"{"goal":"Doc it","kind":"docs","where":["docs/"],"adds":[],"size":"S","protected":[]}"#;
const SPEC: &str = r#"{"goal":"Fix it","kind":"bug","where":["crates/engine/"],"adds":["changes/7.md"],"size":"S","protected":[]}"#;

struct Rig {
    store: Arc<BotStore>,
    pub clock: Arc<FakeClock>,
    fakes: Arc<BuildFakes>,
    pre: Arc<FakePreflight>,
    diffs: Arc<FakeDiffs>,
    ci: Arc<FakeCi>,
    notices: Arc<FakeBuildNotices>,
    pub dir: PathBuf,
    runs: Mutex<u32>,
}

impl Drop for Rig {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn pick(model: &str) -> ModelPick {
    ModelPick {
        tool: "agy".into(),
        model: model.into(),
        effort: "high".into(),
    }
}

fn stat(lines: u32) -> DiffStat {
    DiffStat {
        paths: vec!["crates/engine/src/a.rs".into(), "changes/7.md".into()],
        added: vec!["changes/7.md".into()],
        files: 2,
        lines,
        protected: vec![],
        diff: "diff".into(),
    }
}

fn the_builder() -> Instance {
    let only = ["builder".to_string()];
    let found = templates::find("maintainer").unwrap();
    found.instances("proj", "org", &only).remove(0).0
}

fn rig(name: &str) -> Rig {
    rig_with(name, SPEC)
}

fn rig_with(name: &str, spec: &str) -> Rig {
    rig_issue(name, spec, Some(7))
}

fn rig_issue(name: &str, spec: &str, issue: Option<i64>) -> Rig {
    rig_titled(name, spec, issue, "Fix the count")
}

fn rig_titled(name: &str, spec: &str, issue: Option<i64>, title: &str) -> Rig {
    let dir = std::env::temp_dir().join(format!("nl-build-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let store = Arc::new(BotStore::in_memory_for_tests());
    store
        .set_project_repo(&ProjectRepo {
            project: "proj".into(),
            repo: "owner/repo".into(),
            root: dir.to_string_lossy().into_owned(),
            trusted: vec![],
        })
        .unwrap();
    let mut item = WorkItem::new(ITEM, "proj", "bug", title, 1);
    item.state = State::Building;
    item.organization = "org".into();
    item.issue = issue;
    item.spec = Some(spec.into());
    store.insert_item(&item).unwrap();
    store.upsert_instance(&the_builder()).unwrap();
    let diffs = FakeDiffs::new();
    diffs.enqueue(Ok(stat(30)));
    Rig {
        store,
        clock: FakeClock::at(1_000_000),
        fakes: Arc::new(BuildFakes::default()),
        pre: FakePreflight::new(),
        diffs,
        ci: FakeCi::new(),
        notices: FakeBuildNotices::new(),
        dir,
        runs: Mutex::new(0),
    }
}

impl Rig {
    fn parts(&self, publish: Option<Arc<dyn Publish>>) -> Arc<BuildParts> {
        Arc::new(BuildParts {
            publish: publish.unwrap_or_else(|| self.fakes.clone()),
            checks: self.fakes.clone(),
            write: self.fakes.clone(),
            review: self.fakes.clone(),
            budget: self.fakes.clone(),
            preflight: self.pre.clone(),
            diffs: self.diffs.clone(),
            ci: self.ci.clone(),
            notices: self.notices.clone(),
            outputs: Arc::new(OutputStore::new(&self.dir.join("data"))),
            picks: BuildPicks {
                writer: pick("carbon"),
                step_up: pick("fable"),
            },
            clones: self.dir.join("clones"),
            timing: BuildTiming {
                ci_poll: Duration::from_millis(1),
                ci_limit: Duration::from_millis(50),
            },
        })
    }

    fn run_with(&self, flavor: Flavor, publish: Option<Arc<dyn Publish>>) -> RecipeOutcome {
        self.run_on(flavor, self.parts(publish), CancelToken::new())
    }

    fn run_on(&self, flavor: Flavor, parts: Arc<BuildParts>, cancel: CancelToken) -> RecipeOutcome {
        let n = {
            let mut runs = self.runs.lock().unwrap();
            *runs += 1;
            *runs
        };
        let instance = the_builder();
        let trigger = Trigger {
            id: "proj:builder:build_bug:building".into(),
            bot: "builder".into(),
            project: "proj".into(),
            kind: TriggerKind::Event {
                name: "item.state:building".into(),
            },
            recipe: "build_bug".into(),
            active_hours: None,
            overlap: Overlap::Skip,
            catch_up: CatchUp::Merge,
            budget_share: 50,
            on: true,
            since: 0,
        };
        let run = Run {
            id: format!("run-{n}"),
            item: Some(ITEM.into()),
            trigger: None,
            machine: "local".into(),
            tool: "agy".into(),
            model: "carbon".into(),
            idem_key: build_run_key(ITEM, i64::from(n)),
            started: self.clock.now_ms_for_tests(),
            ended: None,
            outcome: None,
        };
        self.store.start_run(&run).unwrap();
        let ctx = RunCtx {
            run,
            trigger,
            instance,
            store: self.store.clone(),
            clock: self.clock.clone(),
            held: Arc::new(Mutex::new(vec![ITEM.to_string()])),
            bound: Bindings::default(),
        };
        BuildRecipe::new(flavor, parts).run(ctx, cancel)
    }

    fn run(&self, flavor: Flavor) -> RecipeOutcome {
        self.run_with(flavor, None)
    }

    fn item(&self) -> WorkItem {
        self.store.get_item(ITEM).unwrap().unwrap()
    }

    fn wrote(&self, head: &str, test: bool) {
        self.fakes.write.enqueue(Ok(WriteResult {
            worktree: self.dir.join("wt"),
            head: head.into(),
            commits: vec![
                ProofCommit {
                    sha: format!("{head}-t"),
                    role: CommitRole::Test,
                },
                ProofCommit {
                    sha: format!("{head}-f"),
                    role: CommitRole::Fix,
                },
            ],
            test: test.then(|| CheckTest {
                kind: TestKind::Cargo,
                package: "notchling-engine".into(),
                filter: "count".into(),
            }),
            summary: None,
        }));
        self.fakes.budget.enqueue(Ok(BudgetResult {
            five_hour_share: 0.1,
            week_share: 0.2,
            bot_week_share: 0.05,
            resets_at: None,
        }));
    }

    fn repro(&self, main: CheckResult, branch: CheckResult) {
        self.fakes.checks.enqueue(Ok(ChecksResult::Completed {
            node: "m1".into(),
            result: ResultV1 {
                job: "j".into(),
                sha: "h".into(),
                steps: vec![step("repro_main", main), step("repro_branch", branch)],
                repro: Some(Repro { main, branch }),
            },
            outputs: vec![],
        }));
    }

    fn full(&self, failing: Option<&str>) {
        let mut steps = vec![step("fmt", CheckResult::Pass)];
        if let Some(name) = failing {
            steps.push(step(name, CheckResult::Fail));
        } else {
            steps.push(step("clippy", CheckResult::Pass));
        }
        self.fakes.checks.enqueue(Ok(ChecksResult::Completed {
            node: "m1".into(),
            result: ResultV1 {
                job: "j".into(),
                sha: "h".into(),
                steps,
                repro: None,
            },
            outputs: vec![],
        }));
    }

    fn reviewed(&self, verdict: ReviewVerdict) {
        self.fakes.review.enqueue(Ok(StepReviewResult {
            pick: pick("gpt"),
            verdict,
            findings: FindingCounts { must: 0, should: 1 },
            output: Some(sha_of(b"saved report")),
            notes: vec!["rename the helper".into()],
        }));
    }

    fn published(&self, count: usize) {
        for _ in 0..count {
            self.fakes.publish.enqueue(Ok(PublishResult {
                sha: None,
                number: Some(42),
                url: Some("https://example.invalid/pull/42".into()),
            }));
        }
    }

    fn actions(&self) -> Vec<String> {
        self.fakes
            .publish
            .calls()
            .iter()
            .map(|c| match &c.action {
                PublishAction::Push { .. } => "push".to_string(),
                PublishAction::DraftPr { .. } => "draft_pr".to_string(),
                PublishAction::Ready { .. } => "ready".to_string(),
                PublishAction::Label { label, .. } => format!("label:{label}"),
                PublishAction::Comment { .. } => "comment".to_string(),
                _ => "other".to_string(),
            })
            .collect()
    }
}

trait ClockMs {
    fn now_ms_for_tests(&self) -> i64;
}

impl ClockMs for Arc<FakeClock> {
    fn now_ms_for_tests(&self) -> i64 {
        use crate::bots_ports::Clock;
        self.now_ms()
    }
}

fn step(name: &str, result: CheckResult) -> CheckStep {
    CheckStep {
        name: name.into(),
        result,
        ms: 1_000,
        log: format!("{name}.log"),
        again: vec!["net::slow".into()],
        excused: Vec::new(),
        missing: Vec::new(),
        part: None,
    }
}

fn kinds(rig: &Rig) -> Vec<Vec<CheckKind>> {
    rig.fakes
        .checks
        .calls()
        .iter()
        .map(|c| c.manifest.kinds.clone())
        .collect()
}

#[test]
fn bug_goes_from_the_plan_to_a_ready_draft_with_its_proof() {
    let r = rig("bug");
    r.wrote("h1", true);
    r.repro(CheckResult::Fail, CheckResult::Pass);
    r.full(None);
    r.reviewed(ReviewVerdict::Merge);
    r.published(5);
    r.ci.enqueue(Ok(Ci::Pending));
    r.ci.enqueue(Ok(Ci::Green));
    assert_eq!(r.run(Flavor::Bug), RecipeOutcome::Pass);
    let item = r.item();
    assert_eq!(item.state, State::WaitingForYou(Ask::Merge));
    assert_eq!(item.detail.as_deref(), Some("ready"));
    assert_eq!(
        r.actions(),
        [
            "push",
            "draft_pr",
            "ready",
            "label:notchling:ready",
            "comment"
        ]
    );
    assert_eq!(
        kinds(&r),
        vec![
            vec![CheckKind::ReproMain, CheckKind::ReproBranch],
            vec![CheckKind::Full]
        ]
    );
    assert_eq!(r.fakes.write.calls().len(), 1);
    assert_eq!(r.fakes.write.calls()[0].timeout_s, 1_400);
    assert_eq!(r.fakes.write.calls()[0].branch, "agent/7-fix-the-count");
    let build = r.store.build_state(ITEM).unwrap();
    assert_eq!(
        (build.writer_runs, build.pr, build.check_ms),
        (1, Some(42), 4_000)
    );
    let draft = r.fakes.publish.calls().remove(1);
    let PublishAction::DraftPr { proof, .. } = draft.action else {
        panic!("not a draft")
    };
    assert_eq!(proof.head, "h1");
    assert_eq!(proof.issue, 7);
    assert_eq!(proof.commits.len(), 2);
    assert_eq!(proof.checks.len(), 2);
    assert_eq!(proof.checks[1].again, ["net::slow"; 2]);
    assert_eq!(proof.review.model, "gpt");
    assert_eq!(proof.scope.lines, 30);
    assert!(proof.repro.is_some());
    assert_eq!(r.fakes.review.calls().len(), 1);
}

#[test]
fn feature_has_no_repro_and_docs_only_diffs_use_no_runner() {
    let r = rig("feature");
    r.wrote("h1", false);
    r.full(None);
    r.reviewed(ReviewVerdict::Merge);
    r.published(5);
    r.ci.enqueue(Ok(Ci::Green));
    assert_eq!(r.run(Flavor::Feature), RecipeOutcome::Pass);
    assert_eq!(kinds(&r), vec![vec![CheckKind::Full]]);

    let d = rig_with("docs", DOCS_SPEC);
    d.diffs.set(Ok(DiffStat {
        paths: vec!["docs/a.md".into()],
        added: vec![],
        files: 1,
        lines: 4,
        protected: vec![],
        diff: "d".into(),
    }));
    d.wrote("h1", false);
    d.reviewed(ReviewVerdict::Merge);
    d.published(5);
    d.ci.enqueue(Ok(Ci::Green));
    assert_eq!(d.run(Flavor::Docs), RecipeOutcome::Pass);
    assert!(kinds(&d).is_empty());
}

#[test]
fn an_edited_issue_stops_the_build_before_the_writer() {
    let r = rig("edited");
    r.pre.enqueue(Gate0::Refused(Reason::Edited));
    assert_eq!(r.run(Flavor::Bug), RecipeOutcome::Blocked);
    assert!(r.fakes.write.calls().is_empty());
    assert_eq!(r.item().state, State::Blocked(Resume::Building));
    assert_eq!(r.item().detail.as_deref(), Some("edited"));
    assert_eq!(r.pre.asked(), vec![(7, None)]);
}

#[test]
fn two_failed_fixes_give_a_step_up_and_a_third_failure_is_stuck_with_one_notice() {
    let r = rig("stuck");
    for head in ["h1", "h2", "h3", "h4"] {
        r.wrote(head, false);
        r.full(Some("clippy"));
    }
    r.published(1);
    assert_eq!(r.run(Flavor::Feature), RecipeOutcome::Blocked);
    assert_eq!(r.item().state, State::Stuck);
    let writes = r.fakes.write.calls();
    let models: Vec<&str> = writes.iter().map(|w| w.pick.model.as_str()).collect();
    assert_eq!(models, ["carbon", "carbon", "carbon", "fable"]);
    assert_eq!(writes[0].feedback, Vec::<String>::new());
    assert_eq!(writes[1].feedback, vec!["clippy".to_string()]);
    assert_eq!(writes[1].step, Detail::Fixing);
    assert_eq!(writes[3].step, Detail::StepUp);
    let build = r.store.build_state(ITEM).unwrap();
    assert_eq!(
        (build.writer_runs, build.step_ups, build.fix_rounds),
        (3, 1, 2)
    );
    assert_eq!(r.actions(), ["label:notchling:stuck"]);
    assert_eq!(r.notices.told(), vec![(ITEM.to_string(), Told::Stuck)]);
}

#[test]
fn a_repro_that_does_not_fail_on_main_waits_for_you_when_fixes_run_out() {
    let r = rig("repro");
    for head in ["h1", "h2", "h3", "h4"] {
        r.wrote(head, true);
        r.repro(CheckResult::Pass, CheckResult::Pass);
    }
    assert_eq!(r.run(Flavor::Bug), RecipeOutcome::Blocked);
    let item = r.item();
    assert_eq!(item.state, State::WaitingForYou(Ask::Plan));
    assert_eq!(item.detail.as_deref(), Some("repro_unclear"));
    assert_eq!(
        r.notices.told(),
        vec![(ITEM.to_string(), Told::Waiting(Detail::ReproUnclear))]
    );
}

#[test]
fn one_review_fix_round_then_the_second_failure_goes_to_you() {
    let r = rig("review");
    r.wrote("h1", false);
    r.full(None);
    r.reviewed(ReviewVerdict::Changes);
    r.wrote("h2", false);
    r.full(None);
    r.reviewed(ReviewVerdict::Changes);
    assert_eq!(r.run(Flavor::Feature), RecipeOutcome::Blocked);
    let item = r.item();
    assert_eq!(item.state, State::WaitingForYou(Ask::Plan));
    assert_eq!(item.detail.as_deref(), Some("review_split"));
    let writes = r.fakes.write.calls();
    assert_eq!(writes[1].feedback, vec!["rename the helper".to_string()]);
    assert_eq!(r.fakes.review.calls().len(), 2);
    assert!(r.actions().is_empty());
}

#[test]
fn ci_red_gives_one_fix_round_and_the_second_red_waits_for_you() {
    let r = rig("ci");
    r.wrote("h1", false);
    r.full(None);
    r.reviewed(ReviewVerdict::Merge);
    r.published(2);
    r.ci.enqueue(Ok(Ci::Red(vec!["test".into()])));
    r.wrote("h2", false);
    r.full(None);
    r.reviewed(ReviewVerdict::Merge);
    r.published(2);
    r.ci.enqueue(Ok(Ci::Red(vec!["test".into()])));
    assert_eq!(r.run(Flavor::Feature), RecipeOutcome::Blocked);
    let item = r.item();
    assert_eq!(item.state, State::WaitingForYou(Ask::Merge));
    assert_eq!(item.detail.as_deref(), Some("ci_red"));
    assert_eq!(r.actions(), ["push", "draft_pr", "push", "draft_pr"]);
    let told = r.fakes.publish.calls().remove(3);
    let PublishAction::DraftPr { proof, .. } = told.action else {
        panic!("not the pull request text")
    };
    assert_eq!(proof.head, "h2");
    assert_eq!(r.fakes.write.calls()[1].feedback, vec!["test".to_string()]);
    assert_eq!(r.fakes.review.calls().len(), 2);
    assert_eq!(r.ci.asked(), vec!["h1".to_string(), "h2".to_string()]);
    let build = r.store.build_state(ITEM).unwrap();
    assert_eq!((build.ci_rounds, build.pr), (1, Some(42)));
}

#[test]
fn a_change_over_400_lines_waits_for_you_and_runs_no_check() {
    let r = rig("big");
    r.diffs.set(Ok(stat(401)));
    r.wrote("h1", false);
    assert_eq!(r.run(Flavor::Feature), RecipeOutcome::Blocked);
    assert!(kinds(&r).is_empty());
    assert_eq!(r.item().detail.as_deref(), Some("too_big"));
}

#[test]
fn a_path_the_plan_did_not_name_as_protected_waits_for_you() {
    let r = rig("protected");
    let mut s = stat(10);
    s.protected = vec![".github/workflows/ci.yml".into()];
    r.diffs.set(Ok(s));
    r.wrote("h1", false);
    assert_eq!(r.run(Flavor::Feature), RecipeOutcome::Blocked);
    assert_eq!(r.item().detail.as_deref(), Some("protected"));
}

#[test]
fn over_budget_parks_once_and_resumes_when_the_limit_resets() {
    let r = rig("budget");
    r.fakes.budget.enqueue(Ok(BudgetResult {
        five_hour_share: 0.61,
        week_share: 0.2,
        bot_week_share: 0.0,
        resets_at: Some(2_000_000),
    }));
    assert_eq!(r.run(Flavor::Feature), RecipeOutcome::Pass);
    let parked = r.item();
    assert_eq!(parked.state, State::Parked(Resume::Building));
    assert_eq!(parked.detail.as_deref(), Some("budget"));
    assert_eq!(parked.until, Some(2_000_000));
    assert!(r.fakes.write.calls().is_empty());
    assert_eq!(r.run(Flavor::Feature), RecipeOutcome::Pass);
    assert_eq!(r.notices.told().len(), 1);
    r.store.sweep(2_000_001).unwrap();
    assert_eq!(r.item().state, State::Building);
    r.wrote("h1", false);
    r.full(None);
    r.reviewed(ReviewVerdict::Merge);
    r.published(5);
    r.ci.enqueue(Ok(Ci::Green));
    assert_eq!(r.run(Flavor::Feature), RecipeOutcome::Pass);
    assert_eq!(r.notices.told().len(), 1);
    assert_eq!(r.item().state, State::WaitingForYou(Ask::Merge));
}

#[test]
fn the_weekly_bot_share_stops_the_writer() {
    let r = rig("share");
    r.fakes.budget.enqueue(Ok(BudgetResult {
        five_hour_share: 0.0,
        week_share: 0.3,
        bot_week_share: 0.25,
        resets_at: None,
    }));
    assert_eq!(r.run(Flavor::Feature), RecipeOutcome::Pass);
    assert!(matches!(r.item().state, State::Parked(_)));
    assert!(r.fakes.write.calls().is_empty());
}

#[test]
fn a_lost_check_job_is_retried_free_and_a_second_loss_parks() {
    let r = rig("lost");
    r.wrote("h1", false);
    r.fakes.checks.enqueue(Ok(ChecksResult::Lost));
    r.full(None);
    r.reviewed(ReviewVerdict::Merge);
    r.published(5);
    r.ci.enqueue(Ok(Ci::Green));
    assert_eq!(r.run(Flavor::Feature), RecipeOutcome::Pass);
    assert_eq!(r.store.build_state(ITEM).unwrap().fix_rounds, 0);
    assert_eq!(kinds(&r).len(), 2);

    let p = rig("lost2");
    p.wrote("h1", false);
    p.fakes.checks.enqueue(Ok(ChecksResult::Lost));
    p.fakes.checks.enqueue(Ok(ChecksResult::Lost));
    assert_eq!(p.run(Flavor::Feature), RecipeOutcome::Pass);
    assert_eq!(p.item().state, State::Parked(Resume::Building));
    assert_eq!(p.item().detail.as_deref(), Some("no_machine"));
}

#[test]
fn a_push_the_publisher_refused_leaves_its_reason_on_the_run() {
    let r = rig("push-reason");
    r.wrote("h1", false);
    r.full(None);
    r.reviewed(ReviewVerdict::Merge);
    r.fakes.publish.enqueue(Err(BuildFailure {
        reason: "github_response",
    }));
    assert_eq!(r.run(Flavor::Feature), RecipeOutcome::Failed);
    let runs = r.store.recent_runs(None, None, None, 5).unwrap();
    let notes: Vec<Option<String>> = runs
        .iter()
        .map(|run| r.store.run_note(&run.id).unwrap())
        .collect();
    assert_eq!(notes, [Some("github_response".to_string())]);
}

#[test]
fn a_replayed_publish_step_makes_no_second_push_or_pull_request() {
    struct Once {
        inner: Arc<BuildFakes>,
        done: Mutex<HashMap<String, u32>>,
    }
    impl Publish for Once {
        fn publish(&self, q: PublishRequest) -> Result<PublishResult, BuildFailure> {
            let kind = match &q.action {
                PublishAction::Push { .. } => "push",
                PublishAction::DraftPr { .. } => "draft_pr",
                PublishAction::Ready { .. } => "ready",
                PublishAction::Label { .. } => "label",
                PublishAction::Comment { .. } => "comment",
                _ => "other",
            };
            let key = format!(
                "{}:{}:{}:{}:{kind}",
                q.item.item,
                q.state.as_text(),
                q.attempt,
                q.step.as_str()
            );
            let mut done = self.done.lock().unwrap();
            let seen = done.entry(key).or_insert(0);
            if *seen > 0 {
                return Ok(PublishResult::default());
            }
            *seen += 1;
            self.inner.publish(q)
        }
    }
    let r = rig("replay");
    let once: Arc<Once> = Arc::new(Once {
        inner: r.fakes.clone(),
        done: Mutex::new(HashMap::new()),
    });
    r.wrote("h1", false);
    r.full(None);
    r.reviewed(ReviewVerdict::Merge);
    r.published(5);
    assert_eq!(
        r.run_with(Flavor::Feature, Some(once.clone())),
        RecipeOutcome::Failed
    );
    assert_eq!(r.actions(), ["push", "draft_pr"]);
    assert_eq!(r.item().state, State::Review);
    r.store
        .apply(ITEM, ItemEvent::Step(Detail::Publishing), 5, None)
        .unwrap();
    r.ci.enqueue(Ok(Ci::Green));
    assert_eq!(r.run_with(Flavor::Feature, Some(once)), RecipeOutcome::Pass);
    assert_eq!(
        r.actions(),
        [
            "push",
            "draft_pr",
            "ready",
            "label:notchling:ready",
            "comment"
        ]
    );
    assert_eq!(r.fakes.write.calls().len(), 1);
    assert_eq!(r.fakes.review.calls().len(), 1);
    assert_eq!(r.store.build_state(ITEM).unwrap().pr, Some(42));
}

#[test]
fn feedback_and_the_writer_test_survive_a_restart_mid_fix() {
    let r = rig("resume");
    r.wrote("h1", true);
    r.full(Some("clippy"));
    r.run(Flavor::Feature);
    let rows = r
        .store
        .outputs(&notchling_work::bots::outputs::OutputQuery {
            item: Some(ITEM.into()),
            kinds: vec![super::RESUME_KIND.into()],
            limit: 50,
            ..Default::default()
        })
        .unwrap();
    let last = rows.iter().max_by_key(|row| row.n).expect("resume row");
    let bytes = OutputStore::new(&r.dir.join("data"))
        .read(&last.sha)
        .unwrap();
    let saved: super::Resume = serde_json::from_slice(&bytes).unwrap();
    assert!(!saved.feedback.is_empty());
    assert!(saved.test.is_some());
}

#[test]
fn a_recipe_takes_only_the_items_of_its_kind() {
    use super::recipe_fits;
    assert!(recipe_fits("build_bug", Some(SPEC)));
    assert!(!recipe_fits("build_feature", Some(SPEC)));
    assert!(!recipe_fits("build_docs", Some(SPEC)));
    assert!(recipe_fits("build_docs", Some(DOCS_SPEC)));
    assert!(!recipe_fits("build_bug", Some(DOCS_SPEC)));
    assert!(recipe_fits(
        "build_feature",
        Some(&SPEC.replace("\"bug\"", "\"refactor\""))
    ));
    assert!(recipe_fits("build_bug", None));
}

fn review_fails(reason: &'static str) -> (RecipeOutcome, WorkItem) {
    let r = rig(&format!("rf-{reason}"));
    r.wrote("h1", false);
    r.full(None);
    r.fakes.review.enqueue(Err(BuildFailure { reason }));
    let outcome = r.run(Flavor::Feature);
    (outcome, r.item())
}

#[test]
fn a_review_that_hit_a_limit_a_cap_or_no_pick_parks_the_item() {
    for reason in ["limit", "capped", "no_pick"] {
        let (outcome, item) = review_fails(reason);
        assert_eq!(outcome, RecipeOutcome::Pass, "{reason}");
        assert!(matches!(item.state, State::Parked(_)), "{reason}");
        assert_eq!(item.detail.as_deref(), Some("budget"), "{reason}");
        assert!(item.until.is_some(), "{reason}");
    }
}

#[test]
fn an_unparsable_review_goes_to_waiting_for_you() {
    let (outcome, item) = review_fails("unparsable");
    assert_eq!(outcome, RecipeOutcome::Blocked);
    assert_eq!(item.state, State::WaitingForYou(Ask::Plan));
    assert_eq!(item.detail.as_deref(), Some("review_split"));
}

#[test]
fn any_other_review_failure_fails_the_run() {
    for reason in ["failed", "store", "delegate"] {
        let (outcome, item) = review_fails(reason);
        assert_eq!(outcome, RecipeOutcome::Failed, "{reason}");
        assert!(!matches!(item.state, State::Parked(_)), "{reason}");
        assert!(!matches!(item.state, State::WaitingForYou(_)), "{reason}");
    }
}

#[path = "build_fix_tests.rs"]
mod fix_tests;

#[path = "build_park_tests.rs"]
mod park_tests;

#[path = "build_guard_tests.rs"]
mod guard_tests;
