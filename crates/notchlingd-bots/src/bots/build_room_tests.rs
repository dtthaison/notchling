use super::*;
use crate::bots_build::{BuildParts, BuildPicks, BuildRecipe, BuildTiming, Flavor};
use crate::bots_build_ci::FakeCi;
use crate::bots_build_fakes::BuildFakes;
use crate::bots_build_gates::{DiffStat, FakeDiffs, FakePreflight};
use crate::bots_build_notices::FakeBuildNotices;
use crate::bots_build_ports::*;
use crate::bots_review_step::StepReviewer;
use notchling_work::bots::grants::{default_powers, step_up_pick, writer_pick};
use notchling_work::bots::proof::{CheckResult, CommitRole, ProofCommit, ResultV1};
use notchling_work::bots::{templates, State, WorkItem};

const SPEC: &str = r#"{"goal":"Add it","kind":"feature","where":["crates/engine/"],"adds":["changes/7.md"],"size":"S","protected":[]}"#;
const ITEM: &str = "w-1";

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
}

fn pick(model: &str) -> ModelPick {
    ModelPick {
        tool: "agy".into(),
        model: model.into(),
        effort: "high".into(),
    }
}

fn built() -> Built {
    let w = world();
    let mut item = WorkItem::new(ITEM, "p1", "feature", "Add the count", 1);
    item.state = State::Building;
    item.organization = "personal".into();
    item.issue = Some(7);
    item.spec = Some(SPEC.into());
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
            }],
            repro: None,
        },
        outputs: vec![],
    }));
    let diffs = FakeDiffs::new();
    for _ in 0..3 {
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
        w.reviewer.clone(),
        w.store.clone(),
        outputs.clone(),
        w.clock.clone(),
        CancelToken::new(),
    ));
    let parts = Arc::new(BuildParts {
        publish: fakes.clone(),
        checks: fakes.clone(),
        write: fakes.clone(),
        review,
        budget: fakes.clone(),
        preflight: FakePreflight::new(),
        diffs,
        ci: FakeCi::new(),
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
