use super::*;
use crate::bots_build::{BuildParts, BuildPicks, BuildRecipe, BuildTiming, Flavor};
use crate::bots_build_ci::{Ci, FakeCi};
use crate::bots_build_fakes::BuildFakes;
use crate::bots_build_gates::{DiffStat, FakeDiffs, FakePreflight};
use crate::bots_build_notices::FakeBuildNotices;
use crate::bots_build_ports::*;
use crate::bots_review_ports::{Delegate, FakeDelegate, ReviewError};
use crate::bots_review_step::StepReviewer;
use notchling_work::bots::grants::{default_powers, step_up_pick, writer_pick};
use notchling_work::bots::proof::{CheckResult, CommitRole, ProofCommit, ResultV1};
use notchling_work::bots::{templates, Actor, Ask, ItemEvent, State, WorkItem};

const SPEC: &str = r#"{"goal":"Add it","kind":"feature","where":["crates/engine/"],"adds":["changes/7.md"],"size":"S","protected":[]}"#;
const ITEM: &str = "w-1";
const PINNED: &str = "pinned";

struct Open;

impl LimitsGate for Open {
    fn reading(&self, _tool: &str) -> Option<Reading> {
        Some(Reading::room())
    }
}

struct Built {
    w: World,
    dispatcher: Arc<Dispatcher>,
    trigger: Trigger,
    fakes: Arc<BuildFakes>,
    ci: Arc<FakeCi>,
}

fn pick(model: &str) -> ModelPick {
    ModelPick {
        tool: "agy".into(),
        model: model.into(),
        effort: "high".into(),
    }
}

fn built() -> Built {
    built_on(world())
}

fn built_on(w: World) -> Built {
    let delegate: Arc<dyn Delegate> = w.reviewer.clone();
    built_asking(w, delegate)
}

fn built_asking(w: World, delegate: Arc<dyn Delegate>) -> Built {
    let mut item = WorkItem::new(ITEM, "p1", "feature", "Add the count", 1);
    item.state = State::Building;
    item.organization = "personal".into();
    item.issue = Some(7);
    item.spec = Some(SPEC.into());
    item.pinned_sha = Some(PINNED.into());
    w.store.insert_item(&item).unwrap();
    w.store
        .upsert_instance(&Instance {
            bot: "builder".into(),
            project: "p1".into(),
            organization: "personal".into(),
            level: Level::Active,
            follow: Follow::Pin,
            template: TemplateRef {
                id: "maintainer".into(),
                version: 1,
                hash: "h".into(),
            },
        })
        .unwrap();
    w.store
        .upsert_grant(&Grant {
            bot: "builder".into(),
            project: "p1".into(),
            tools: Vec::new(),
            paths: Vec::new(),
            network: Vec::new(),
            commands: Vec::new(),
            card_id: "c3".into(),
            expires_at: 1 << 50,
        })
        .unwrap();
    let powers = default_powers(writer_pick(), step_up_pick());
    assert!(w
        .store
        .set_grant_powers("builder", "p1", "c3", &powers, 1)
        .unwrap());
    let triggers = templates::builder().triggers("p1", 0);
    for trigger in &triggers {
        w.store.add_trigger(trigger).unwrap();
    }
    let trigger = triggers
        .into_iter()
        .find(|t| t.recipe == templates::BUILD_FEATURE_RECIPE)
        .expect("a feature trigger");

    let fakes = Arc::new(BuildFakes::default());
    fakes.budget.enqueue(Ok(BudgetResult {
        five_hour_share: 0.1,
        week_share: 0.2,
        bot_week_share: 0.05,
        resets_at: None,
    }));
    fakes.write.enqueue(Ok(WriteResult {
        worktree: w.root.join("wt"),
        head: "h1".into(),
        commits: vec![ProofCommit {
            sha: "h1-f".into(),
            role: CommitRole::Fix,
        }],
        test: None,
        summary: None,
    }));
    fakes.checks.enqueue(Ok(ChecksResult::Completed {
        node: "m1".into(),
        result: ResultV1 {
            job: "j".into(),
            sha: "h1".into(),
            steps: vec![CheckStep {
                name: "clippy".into(),
                result: CheckResult::Pass,
                ms: 1_000,
                log: "clippy.log".into(),
                again: Vec::new(),
                excused: Vec::new(),
                missing: Vec::new(),
                part: None,
            }],
            repro: None,
        },
        outputs: vec![],
    }));
    let diffs = FakeDiffs::new();
    for _ in 0..6 {
        diffs.enqueue(Ok(DiffStat {
            paths: vec!["crates/engine/src/a.rs".into(), "changes/7.md".into()],
            added: vec!["changes/7.md".into()],
            files: 2,
            lines: 30,
            protected: vec![],
            diff: "diff".into(),
        }));
    }
    let outputs = Arc::new(OutputStore::new(&w.root.join("data")));
    let review = Arc::new(StepReviewer::new(
        delegate,
        w.store.clone(),
        outputs.clone(),
        w.clock.clone(),
        CancelToken::new(),
    ));
    let ci = FakeCi::new();
    let parts = Arc::new(BuildParts {
        publish: fakes.clone(),
        checks: fakes.clone(),
        write: fakes.clone(),
        review,
        budget: fakes.clone(),
        preflight: FakePreflight::new(),
        diffs,
        ci: ci.clone(),
        notices: FakeBuildNotices::new(),
        outputs,
        picks: BuildPicks {
            writer: pick("carbon"),
            step_up: pick("fable"),
        },
        clones: w.root.join("clones"),
        timing: BuildTiming {
            ci_poll: std::time::Duration::from_millis(1),
            ci_limit: std::time::Duration::from_millis(50),
        },
    });
    let switches = Arc::new(Switches::off());
    let dispatcher = Dispatcher::new(Parts {
        store: w.store.clone(),
        clock: w.clock.clone(),
        limits: Arc::new(Open),
        recipes: Arc::new(Recipes::new().with(Arc::new(BuildRecipe::new(Flavor::Feature, parts)))),
        notices: Arc::new(NoNotices),
        cards: Arc::new(NoCards),
        plans: Arc::new(NoPlanCards),
        jitter: Arc::new(FixedJitter(2 * JITTER_LOW_MS)),
        switches: switches.clone(),
        events: None,
    });
    switches.bots.set(true);
    Built {
        w,
        dispatcher,
        trigger,
        fakes,
        ci,
    }
}

impl Drop for Built {
    fn drop(&mut self) {
        self.dispatcher.close();
    }
}

impl Built {
    fn tick(&self, at: i64) -> u32 {
        self.w.clock.set(at);
        let report = self.dispatcher.tick();
        assert!(self.dispatcher.wait_idle(WAIT), "the run ends in time");
        report.fired
    }

    fn item(&self) -> WorkItem {
        self.w.store.get_item(ITEM).unwrap().unwrap()
    }

    fn held(&self) -> Option<String> {
        self.dispatcher.hold_of(&self.trigger).map(|(_, why)| why)
    }

    fn published(&self, times: usize) {
        for _ in 0..times {
            self.fakes.publish.enqueue(Ok(PublishResult {
                number: Some(5),
                ..PublishResult::default()
            }));
        }
    }

    fn failed_runs(&self) -> i64 {
        self.w.store.build_attempts(ITEM).unwrap().failed
    }
}

fn codex_on_with_room(w: &World) {
    std::fs::create_dir_all(w.root.join("codex")).unwrap();
    let listed = json!({"models": [{
        "slug": "gpt-6.3-astra",
        "visibility": "list",
        "supported_reasoning_levels": [{"effort": "high"}, {"effort": "xhigh"}],
    }]});
    std::fs::write(
        w.root.join("codex").join("models_cache.json"),
        listed.to_string(),
    )
    .unwrap();
    std::fs::write(w.root.join("fake-codex"), "").unwrap();
    delegation(&w.root, "delegateCodex", json!(true));
    let week = Window {
        label: "Week".into(),
        percent: 5.0,
        resets_at: None,
        projected: false,
    };
    quota::save(
        &w.root.join("quota"),
        "codex",
        &Quota {
            fetched: now_secs(),
            signed_in: true,
            reached: None,
            pools: vec![Pool {
                name: "Codex".into(),
                windows: vec![week],
            }],
        },
    );
}

#[test]
fn codex_cannot_review_a_build_so_the_build_waits_for_a_tool_that_can() {
    let b = built();
    codex_on_with_room(&b.w);
    b.w.daemon.accounts(Vec::new());
    assert_eq!(b.tick(START), 1);
    assert_eq!(b.item().state, State::Review);
    for minute in 1..4 {
        assert_eq!(b.tick(START + minute * MINUTE), 0);
    }
    assert_eq!(b.item().state, State::Review);
    assert_eq!(b.failed_runs(), 0);
    let said = b.held().expect("held");
    let codex = "Codex: It can't review without running commands.";
    assert!(said.contains(codex), "{said}");

    b.w.daemon.accounts(claude_accounts());
    b.w.claude.push(claude_reply(MERGE));
    assert_eq!(b.tick(START + 5 * MINUTE), 1);
    assert_eq!(b.w.claude.specs().len(), 1);
}

fn finishes_on_the_second_tool(agy: Arc<FakeAcpSpawner>) {
    let b = built_on(world_with(Vec::new(), agy));
    b.w.claude.push(claude_reply(MERGE));
    b.published(5);
    b.ci.enqueue(Ok(Ci::Green));
    assert_eq!(b.tick(START), 1);
    assert_eq!(b.item().state, State::WaitingForYou(Ask::Merge));
    assert_eq!(b.failed_runs(), 0);
    assert_eq!(b.w.claude.specs().len(), 1);
}

#[test]
fn a_broken_first_review_tool_gives_the_second_its_turn_in_the_same_run() {
    finishes_on_the_second_tool(helium_error("the server closed"));
}

#[test]
fn a_first_review_tool_at_its_limit_gives_the_second_its_turn_in_the_same_run() {
    finishes_on_the_second_tool(helium_error("Individual quota reached. Resets in 5d"));
}

#[test]
fn a_push_that_failed_once_is_tried_again_and_the_build_finishes() {
    let b = built();
    b.w.claude.push(claude_reply(MERGE));
    b.fakes.publish.enqueue(Err(BuildFailure {
        reason: "push_failed",
    }));
    assert_eq!(b.tick(START), 1);
    assert_eq!(b.item().state, State::Review);
    assert_eq!(b.failed_runs(), 1);

    b.published(5);
    b.ci.enqueue(Ok(Ci::Green));
    assert_eq!(b.tick(START + MINUTE), 1);
    assert_eq!(b.item().state, State::WaitingForYou(Ask::Merge));
    assert_eq!(b.w.claude.specs().len(), 1);
}

#[test]
fn a_build_whose_checks_on_github_could_not_be_read_is_picked_up_again() {
    let b = built();
    b.w.claude.push(claude_reply(MERGE));
    b.published(2);
    b.ci.enqueue(Err(BuildFailure { reason: "ci_read" }));
    assert_eq!(b.tick(START), 1);
    assert_eq!(b.item().state, State::Review);
    assert_eq!(b.failed_runs(), 1);

    b.published(3);
    b.ci.enqueue(Ok(Ci::Green));
    assert_eq!(b.tick(START + MINUTE), 1);
    assert_eq!(b.item().state, State::WaitingForYou(Ask::Merge));
    assert!(b.ci.asked().len() > 2);
}

#[test]
fn a_push_that_keeps_failing_ends_in_stuck_after_three_runs() {
    let b = built();
    b.w.claude.push(claude_reply(MERGE));
    for minute in 0..3 {
        assert_eq!(b.tick(START + minute * MINUTE), 1);
        assert_eq!(b.item().state, State::Review);
        assert_eq!(b.failed_runs(), minute + 1);
    }
    assert_eq!(b.tick(START + 3 * MINUTE), 1);
    assert_eq!(b.item().state, State::Stuck);
    assert_eq!(b.tick(START + 4 * MINUTE), 0);
    assert_eq!(b.w.claude.specs().len(), 1);
}

#[test]
fn a_paid_review_that_reads_like_a_limit_runs_three_times_and_then_goes_to_the_user() {
    let b = built();
    for _ in 0..6 {
        let wall = "Individual quota reached. Resets in 2h";
        b.w.claude.push(claude_reply(wall));
    }
    for hour in 0..6 {
        b.tick(START + hour * 61 * MINUTE);
    }
    assert_eq!(b.w.claude.specs().len(), 3);
    assert_eq!(b.item().state, State::WaitingForYou(Ask::Plan));
    assert_eq!(b.item().detail.as_deref(), Some("review_split"));
}

#[test]
fn a_publisher_busy_with_another_build_is_waited_for_and_never_ends_in_stuck() {
    let b = built();
    b.w.claude.push(claude_reply(MERGE));
    let busy = || {
        b.fakes.publish.enqueue(Err(BuildFailure {
            reason: "publisher_busy",
        }))
    };
    for minute in 0..5 {
        busy();
        assert_eq!(b.tick(START + minute * MINUTE), 1);
        assert_eq!(b.item().state, State::Review);
    }
    b.published(2);
    busy();
    b.ci.enqueue(Ok(Ci::Green));
    assert_eq!(b.tick(START + 5 * MINUTE), 1);
    assert_eq!(b.item().state, State::Review);
    assert_eq!(b.failed_runs(), 0);

    b.published(5);
    b.ci.enqueue(Ok(Ci::Green));
    assert_eq!(b.tick(START + 6 * MINUTE), 1);
    assert_eq!(b.item().state, State::WaitingForYou(Ask::Merge));
    assert_eq!(b.w.claude.specs().len(), 1);
}

#[test]
fn a_build_whose_review_tool_is_refused_waits_and_goes_on_when_there_is_one() {
    let b = built();
    b.w.daemon.accounts(Vec::new());
    assert_eq!(b.tick(START), 1);
    assert_eq!(b.item().state, State::Review);
    let attempts = b.w.store.build_attempts(ITEM).unwrap();
    let said = format!("{AGY_OUT} Claude: No free account is available. {OFF_CODEX}");
    for minute in 1..4 {
        assert_eq!(b.tick(START + minute * MINUTE), 0);
        assert_eq!(b.held(), Some(said.clone()));
    }
    assert_eq!(b.item().state, State::Review);
    assert_eq!(b.w.store.build_attempts(ITEM).unwrap(), attempts);
    assert!(b.w.claude.specs().is_empty());

    b.w.daemon.accounts(claude_accounts());
    b.w.claude.push(claude_reply(MERGE));
    assert_eq!(b.tick(START + 5 * MINUTE), 1);
    assert_eq!(b.w.claude.specs().len(), 1);
    assert_eq!(b.held(), None);
}

fn three_reviewers() -> Arc<FakeDelegate> {
    let pick = |tool: &str, model: &str| (tool.to_string(), model.to_string(), "high".to_string());
    Arc::new(
        FakeDelegate::default()
            .with_picks("review-final", &[pick("claude", "opus-x")])
            .with_picks(
                "review",
                &[pick("agy", "gemini-r"), pick("agy", "gemini-s")],
            ),
    )
}

fn walled(delegate: &Arc<FakeDelegate>) -> Built {
    let b = built_asking(world(), delegate.clone());
    for _ in 0..3 {
        delegate.reply(Err(ReviewError::ReplyLimit { resets_at: 9 }));
    }
    assert_eq!(b.tick(START), 1);
    assert_eq!(b.item().state, State::WaitingForYou(Ask::Plan));
    assert_eq!(delegate.asked().len(), 3);
    b
}

fn write_again(b: &Built) {
    b.fakes.budget.enqueue(Ok(BudgetResult {
        five_hour_share: 0.1,
        week_share: 0.2,
        bot_week_share: 0.05,
        resets_at: None,
    }));
    b.fakes.write.enqueue(Ok(WriteResult {
        worktree: b.w.root.join("wt"),
        head: "h1".into(),
        commits: vec![ProofCommit {
            sha: "h1-f".into(),
            role: CommitRole::Fix,
        }],
        test: None,
        summary: None,
    }));
    b.fakes.checks.enqueue(Ok(ChecksResult::Completed {
        node: "m1".into(),
        result: ResultV1 {
            job: "j2".into(),
            sha: "h1".into(),
            steps: vec![CheckStep {
                name: "clippy".into(),
                result: CheckResult::Pass,
                ms: 1_000,
                log: "clippy.log".into(),
                again: Vec::new(),
                excused: Vec::new(),
                missing: Vec::new(),
                part: None,
            }],
            repro: None,
        },
        outputs: vec![],
    }));
}

#[test]
fn a_retry_the_user_asks_for_after_a_walled_review_asks_a_tool_again() {
    let delegate = three_reviewers();
    let b = walled(&delegate);
    b.w.store
        .apply(ITEM, ItemEvent::PlanApproved, START + 1, None)
        .unwrap();
    write_again(&b);
    delegate.reply(Ok(MERGE.into()));
    b.published(5);
    b.ci.enqueue(Ok(Ci::Green));
    assert_eq!(b.tick(START + MINUTE), 1);
    assert_eq!(delegate.asked().len(), 4);
    assert_eq!(b.item().state, State::WaitingForYou(Ask::Merge));
}

#[test]
fn a_build_queued_again_starts_its_count_of_walls_over() {
    let delegate = three_reviewers();
    let b = built_asking(world(), delegate.clone());
    let wall = || Err(ReviewError::ReplyLimit { resets_at: 9 });
    delegate.reply(wall());
    delegate.reply(wall());
    delegate.reply(Err(ReviewError::Limit { resets_at: 9 }));
    assert_eq!(b.tick(START), 1);
    assert!(matches!(b.item().state, State::Parked(_)));
    let at = START + 1;
    b.w.store.apply(ITEM, ItemEvent::Stop, at, None).unwrap();
    let again =
        b.w.store
            .queue_again(ITEM, PINNED, at, None, &Actor::code());
    assert!(again.unwrap());
    delegate.reply(wall());
    delegate.reply(Ok(MERGE.into()));
    b.published(5);
    b.ci.enqueue(Ok(Ci::Green));
    assert_eq!(b.tick(START + MINUTE), 1);
    assert_eq!(delegate.asked().len(), 5);
    assert_eq!(b.item().state, State::WaitingForYou(Ask::Merge));
}
