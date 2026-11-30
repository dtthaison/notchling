use super::{PlanParts, PlanQueue, PlanRecipe, PlanTiming};
use crate::bots_dispatch::{Dispatcher, Parts};
use crate::bots_plan_card_port::{FakePlanCards, NoPlanCards};
use crate::bots_plan_notices::{Blocked, FakePlanNotices};
use crate::bots_plan_session::{
    FakePlanSession, FenceDir, Opened, PlanError, PlanSession, PlanStart,
};
use crate::bots_ports::{FakeClock, FixedJitter, LimitsGate, NoCards, NoNotices, Reading};
use crate::bots_recipe::{CancelToken, Recipe, RecipeOutcome, Recipes, RunCtx};
use crate::bots_worktrees::PlanWorktrees;
use crate::switches::Switches;
use notchling_engine::bots::outputs::{NewOutput, OutputStore, Trust};
use notchling_engine::bots::preflight::{text_sha256, QUEUED};
use notchling_engine::bots::reports::Report;
use notchling_engine::bots::review_state::ProjectRepo;
use notchling_engine::bots::templates;
use notchling_engine::bots::worktrees::{Worktree, WorktreeError};
use notchling_engine::bots::{
    Ask, BotStore, Follow, Grant, Instance, Level, Resume, Run, State, TemplateRef, Trigger,
    TriggerKind, WorkItem,
};
use notchling_engine::github::{Error, FakeGitHub, GitHub, Repo};
use serde_json::{json, Value};
use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

const HOUR: i64 = 3_600_000;
const FAR: i64 = 1 << 50;
const WAIT: Duration = Duration::from_secs(10);
const OWNER: &str = "dtthaison";
const TITLE: &str = "Fix the count";
const BODY: &str = "The count is wrong";
const T1: &str = "2026-11-08T10:00:00Z";
const T2: &str = "2026-11-08T11:00:00Z";
const T3: &str = "2026-11-08T12:00:00Z";

struct Room;

impl LimitsGate for Room {
    fn reading(&self, _tool: &str) -> Option<Reading> {
        Some(Reading::room())
    }
}

struct Scratch(PathBuf);

impl Scratch {
    fn new(name: &str) -> Scratch {
        let dir = std::env::temp_dir().join(format!("nl-pl-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("project")).unwrap();
        Scratch(std::fs::canonicalize(dir).unwrap())
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

const BASE: &str = "1111111111111111111111111111111111111111";

struct FakeWorktrees(PathBuf);

impl PlanWorktrees for FakeWorktrees {
    fn prepare(
        &self,
        organization: &str,
        repo: &Repo,
        item: &str,
        base: Option<&str>,
        record: &dyn Fn(&Worktree) -> bool,
    ) -> Result<Worktree, WorktreeError> {
        assert_eq!(organization, "personal");
        assert_eq!(repo.full(), "dtthaison/r");
        assert!(base.is_none_or(|sha| sha == BASE));
        let root = self.0.join("bots/worktrees").join(item);
        let tree = Worktree {
            clone: self.0.join("bots/clones/personal/dtthaison-r.git"),
            root: root.clone(),
            base: BASE.into(),
        };
        if !record(&tree) {
            return Err(WorktreeError::Checkout);
        }
        std::fs::create_dir_all(&root).unwrap();
        let guard = root.join("tools/guard");
        std::fs::create_dir_all(&guard).unwrap();
        std::fs::write(
            guard.join("zones.json"),
            r#"{"auto":["crates/app/**"],"new_files_only":[]}"#,
        )
        .unwrap();
        Ok(tree)
    }

    fn tracked(&self, tree: &Worktree) -> Option<Vec<String>> {
        assert!(tree.root.starts_with(self.0.join("bots/worktrees")));
        Some(vec![
            "crates/app/src/inbox/view.rs".to_string(),
            "crates/app/src/inbox/row.rs".to_string(),
        ])
    }
}

#[derive(Clone)]
enum Step {
    Pass(Value),
    Blocked,
    Silent,
    Hang,
}

struct Scripted {
    inner: FakePlanSession,
    store: Arc<BotStore>,
    outputs: Arc<OutputStore>,
    script: Mutex<VecDeque<Step>>,
    last: Mutex<(String, String)>,
    limit: Option<i64>,
}

impl PlanSession for Scripted {
    fn open(&self, start: &PlanStart, cancel: &CancelToken) -> Result<Opened, PlanError> {
        *self.last.lock().unwrap() = (start.run.clone(), start.item.clone());
        self.inner.set_alive(true);
        self.inner.open(start, cancel)
    }

    fn send(&self, opened: &Opened, text: &str) -> Result<(), PlanError> {
        self.inner.send(opened, text)?;
        let (run, item) = self.last.lock().unwrap().clone();
        let step = self
            .script
            .lock()
            .unwrap()
            .pop_front()
            .unwrap_or(Step::Silent);
        let report = |outcome: &str, sha: Option<String>, question: Option<&str>| Report {
            run: run.clone(),
            item: item.clone(),
            outcome: outcome.to_string(),
            summary: String::new(),
            result_sha: sha,
            question: question.map(str::to_string),
            choices: None,
            at: 1,
        };
        match step {
            Step::Pass(spec) => {
                let new = NewOutput {
                    kind: "spec",
                    mime: "application/json",
                    run: &run,
                    item: Some(&item),
                    bot: "planner",
                    project: "p",
                    trust: Trust::Bot,
                    created_ms: 1,
                };
                let sha = self
                    .outputs
                    .put(&self.store, &new, spec.to_string().as_bytes())
                    .unwrap();
                self.store
                    .put_report(&report("pass", Some(sha), None), "bot")
                    .unwrap();
            }
            Step::Blocked => {
                self.store
                    .put_report(&report("blocked", None, Some("which one?")), "bot")
                    .unwrap();
            }
            Step::Silent => self.inner.set_alive(false),
            Step::Hang => {}
        }
        Ok(())
    }

    fn alive(&self, opened: &Opened) -> bool {
        self.inner.alive(opened)
    }

    fn stop(&self, opened: &Opened) {
        self.inner.stop(opened)
    }

    fn limit_hit(&self, _opened: &Opened) -> Option<i64> {
        self.limit
    }
}

fn opened(n: usize) -> Result<Opened, PlanError> {
    Ok(Opened {
        job: format!("job{n}"),
        session: format!("0f3a8c1e-2b4d-4e6f-8a9b-1c2d3e4f5a{n:02}"),
        pid: None,
    })
}

fn good() -> Value {
    json!({"v": 1, "goal": "Show the count in the row", "kind": "bug",
        "where": ["crates/app/src/inbox/view.rs"], "adds": ["crates/app/src/inbox/count.rs"],
        "doneWhen": ["A test fails on main and passes here"], "agentPath": "notchling inbox list --json",
        "outOfScope": ["The phone"], "size": "S", "split": []})
}

struct Rig {
    _dir: Scratch,
    store: Arc<BotStore>,
    clock: Arc<FakeClock>,
    gh: Arc<FakeGitHub>,
    session: Arc<Scripted>,
    cards: Arc<FakePlanCards>,
    notices: Arc<FakePlanNotices>,
    outputs: Arc<OutputStore>,
    fences: Arc<FenceDir>,
    recipe: Arc<PlanRecipe>,
    switches: Arc<Switches>,
    dispatcher: Arc<Dispatcher>,
}

struct Setup {
    author: &'static str,
    labeler: &'static str,
    edited: bool,
    script: Vec<Step>,
    timing: PlanTiming,
    outage: Vec<Error>,
    limit: Option<i64>,
}

fn setup() -> Setup {
    Setup {
        author: OWNER,
        labeler: OWNER,
        edited: false,
        script: Vec::new(),
        outage: Vec::new(),
        limit: None,
        timing: PlanTiming {
            limit: Duration::from_millis(400),
            poll: Duration::from_millis(5),
        },
    }
}

fn serve(gh: &FakeGitHub, s: &Setup) {
    let t = gh.transport();
    for error in &s.outage {
        t.fail("repos/dtthaison/r/issues/5", error.clone());
    }
    t.ok(
        "repos/dtthaison/r/issues/5",
        &json!({"number": 5, "state": "open", "updated_at": T3,
            "labels": [{"name": QUEUED}, {"name": "bug"}], "title": TITLE, "body": BODY,
            "user": {"login": s.author}})
        .to_string(),
        None,
    );
    t.ok(
        "repos/dtthaison/r/issues/5/timeline?per_page=100&page=1",
        &json!([{"event": "labeled", "created_at": T1,
            "label": {"name": QUEUED, "color": "ededed"},
            "actor": {"login": s.labeler, "type": "User"}}])
        .to_string(),
        None,
    );
    t.ok(
        "repos/dtthaison/r/issues/5/timeline?per_page=100&page=2",
        "[]",
        None,
    );
    let nodes = if s.edited {
        vec![json!({"editedAt": T2, "deletedAt": null})]
    } else {
        Vec::new()
    };
    let last = if s.edited { json!(T2) } else { Value::Null };
    t.ok(
        "graphql",
        &json!({"data": {"repository": {"issue": {"lastEditedAt": last,
            "userContentEdits": {"nodes": nodes, "pageInfo": {"hasNextPage": false}}}}}})
        .to_string(),
        None,
    );
    t.ok(
        "repos/dtthaison/r/issues?labels=notchling:queued",
        &json!([{"number": 5, "state": "open", "updated_at": T3,
            "labels": [{"name": QUEUED}, {"name": "bug"}], "title": TITLE, "body": BODY,
            "user": {"login": s.author}}])
        .to_string(),
        None,
    );
}

fn rig(name: &str, s: Setup) -> Rig {
    let dir = Scratch::new(name);
    let store = Arc::new(BotStore::in_memory_for_tests());
    let clock = FakeClock::at(10 * HOUR);
    let gh = Arc::new(FakeGitHub::fake());
    serve(&gh, &s);
    let outputs = Arc::new(OutputStore::new(&dir.0.join("data")));
    let fences = Arc::new(FenceDir::new(&dir.0.join("data")));
    let session = Arc::new(Scripted {
        inner: FakePlanSession::new((1..=8).map(opened).collect()),
        store: store.clone(),
        outputs: outputs.clone(),
        script: Mutex::new(s.script.into()),
        last: Mutex::new((String::new(), String::new())),
        limit: s.limit,
    });
    let cards = Arc::new(FakePlanCards::new());
    let notices = FakePlanNotices::new();
    let github: Arc<dyn GitHub> = gh.clone();
    let recipe = Arc::new(
        PlanRecipe::new(PlanParts {
            github,
            session: session.clone(),
            fences: fences.clone(),
            outputs: outputs.clone(),
            cards: cards.clone(),
            notices: notices.clone(),
            worktrees: Arc::new(FakeWorktrees(dir.0.join("data"))),
            hook_command: "notchling hook".to_string(),
        })
        .with_timing(s.timing),
    );
    store
        .set_project_repo(&ProjectRepo {
            project: "p".into(),
            repo: "dtthaison/r".into(),
            root: dir.0.join("project").to_string_lossy().into_owned(),
            trusted: Vec::new(),
        })
        .unwrap();
    store.upsert_instance(&instance()).unwrap();
    store.upsert_grant(&grant()).unwrap();
    for t in item_triggers() {
        store.add_trigger(&t).unwrap();
    }
    let switches = Arc::new(Switches::off());
    switches.bots.set(true);
    let dispatcher = dispatcher(&store, &clock, &switches, recipe.clone());
    Rig {
        _dir: dir,
        store,
        clock,
        gh,
        session,
        cards,
        notices,
        outputs,
        fences,
        recipe,
        switches,
        dispatcher,
    }
}

fn dispatcher(
    store: &Arc<BotStore>,
    clock: &Arc<FakeClock>,
    switches: &Arc<Switches>,
    recipe: Arc<PlanRecipe>,
) -> Arc<Dispatcher> {
    let d = Dispatcher::new(Parts {
        store: store.clone(),
        clock: clock.clone(),
        limits: Arc::new(Room),
        recipes: Arc::new(Recipes::new().with(recipe)),
        notices: Arc::new(NoNotices),
        cards: Arc::new(NoCards),
        plans: Arc::new(NoPlanCards),
        jitter: Arc::new(FixedJitter(60_000)),
        switches: switches.clone(),
        events: None,
    });
    d.listen();
    d
}

fn instance() -> Instance {
    Instance {
        bot: "planner".to_string(),
        project: "p".to_string(),
        organization: "personal".to_string(),
        level: Level::Active,
        follow: Follow::Pin,
        template: TemplateRef {
            id: "maintainer".to_string(),
            version: 1,
            hash: "h".to_string(),
        },
    }
}

fn grant() -> Grant {
    Grant {
        bot: "planner".to_string(),
        project: "p".to_string(),
        tools: Vec::new(),
        paths: Vec::new(),
        network: Vec::new(),
        commands: Vec::new(),
        card_id: "c1".to_string(),
        expires_at: FAR,
    }
}

fn item_triggers() -> Vec<Trigger> {
    templates::planner()
        .triggers("p", 0)
        .into_iter()
        .filter(|t| matches!(t.kind, TriggerKind::Event { .. }))
        .collect()
}

fn seed(r: &Rig, id: &str, state: State) {
    let mut item = WorkItem::new(id, "p", "bug", TITLE, 1);
    item.state = state;
    item.origin = "issue".to_string();
    item.organization = "personal".to_string();
    item.issue = Some(5);
    item.pinned_sha = Some(text_sha256(TITLE, BODY));
    item.dedupe_key = Some("issue:5".to_string());
    r.store.insert_item(&item).unwrap();
}

fn go(r: &Rig) -> u32 {
    let fired = r.dispatcher.tick().fired;
    assert!(r.dispatcher.wait_idle(WAIT));
    fired
}

fn state(r: &Rig, id: &str) -> State {
    r.store.get_item(id).unwrap().unwrap().state
}

fn detail(r: &Rig, id: &str) -> Option<String> {
    r.store.get_item(id).unwrap().unwrap().detail
}

fn ctx(r: &Rig) -> RunCtx {
    let run = Run {
        id: "run-q".to_string(),
        item: None,
        trigger: None,
        machine: "local".to_string(),
        tool: String::new(),
        model: String::new(),
        idem_key: "q".to_string(),
        started: 10 * HOUR,
        ended: None,
        outcome: None,
    };
    RunCtx {
        run,
        trigger: item_triggers().remove(0),
        instance: instance(),
        store: r.store.clone(),
        clock: r.clock.clone(),
        held: Arc::new(Mutex::new(Vec::new())),
        bound: Arc::new(Mutex::new(Vec::new())),
    }
}

#[test]
fn plan_session_uses_the_bot_worktree_and_opens_one_card_across_ticks_and_restart() {
    let r = rig(
        "one-card",
        Setup {
            script: vec![Step::Pass(good())],
            ..setup()
        },
    );
    std::fs::create_dir_all(r._dir.0.join("project/.claude")).unwrap();
    std::fs::write(
        r._dir.0.join("project/.claude/settings.local.json"),
        r#"{"enabledPlugins":{"plugin":true}}"#,
    )
    .unwrap();
    seed(&r, "w-1", State::Queued);
    assert_eq!(go(&r), 1);
    assert_eq!(go(&r), 0);
    assert_eq!(state(&r, "w-1"), State::WaitingForYou(Ask::Plan));
    let opened = r.cards.opened();
    assert_eq!(opened.len(), 1);
    assert_eq!(opened[0].1.issue, 5);
    assert!(!opened[0].1.outside);
    assert_eq!(opened[0].1.spec["goal"], "Show the count in the row");
    assert_eq!(opened[0].1.spec["base"], BASE);
    assert_eq!(opened[0].1.spec["protected"], json!([]));
    let again = dispatcher(&r.store, &r.clock, &r.switches, r.recipe.clone());
    assert_eq!(again.tick().fired, 0);
    assert_eq!(r.cards.opened().len(), 1);
    assert_eq!(r.session.inner.starts().len(), 1);
    let start = &r.session.inner.starts()[0];
    assert_eq!(start.folder, r._dir.0.join("data/bots/worktrees/w-1"));
    assert_eq!(r.store.plan_base("w-1").unwrap().as_deref(), Some(BASE));
    assert_eq!(start.model, "opus");
    assert_eq!(start.effort, "xhigh");
    assert!(r.fences.exists(&start.run));
    let sent = r.session.inner.sent();
    assert!(sent[0].contains(TITLE) && sent[0].contains("w-1"));
    let stored = r.store.get_item("w-1").unwrap().unwrap();
    assert!(stored.spec.is_some());
    assert_eq!(stored.size.as_deref(), Some("S"));
}

#[test]
fn an_edited_issue_gets_no_plan_and_no_session() {
    let r = rig(
        "edited",
        Setup {
            edited: true,
            ..setup()
        },
    );
    seed(&r, "w-1", State::Queued);
    go(&r);
    assert_eq!(state(&r, "w-1"), State::Blocked(Resume::Queued));
    assert_eq!(detail(&r, "w-1").as_deref(), Some("edited"));
    assert!(r.session.inner.starts().is_empty());
}

#[test]
fn an_issue_not_queued_by_the_maintainer_gets_no_session() {
    let r = rig(
        "not-maintainer",
        Setup {
            labeler: "someone-else",
            ..setup()
        },
    );
    seed(&r, "w-1", State::Queued);
    go(&r);
    assert_eq!(state(&r, "w-1"), State::Blocked(Resume::Queued));
    assert_eq!(detail(&r, "w-1").as_deref(), Some("not_maintainer"));
    assert!(r.session.inner.starts().is_empty());
}

#[test]
fn an_issue_the_app_authored_without_a_ledger_row_gets_no_session() {
    let r = rig(
        "app-authored",
        Setup {
            author: "notchling-agents[bot]",
            ..setup()
        },
    );
    seed(&r, "w-1", State::Queued);
    go(&r);
    assert_eq!(state(&r, "w-1"), State::Blocked(Resume::Queued));
    assert_eq!(detail(&r, "w-1").as_deref(), Some("not_filed"));
    assert!(r.session.inner.starts().is_empty());
}

#[test]
fn two_failed_attempts_block_the_item_with_one_notice_and_no_third_run() {
    let r = rig("two-fails", setup());
    seed(&r, "w-1", State::Queued);
    assert_eq!(go(&r), 1);
    assert_eq!(state(&r, "w-1"), State::Planning);
    assert!(r.notices.told().is_empty());
    assert_eq!(go(&r), 1);
    assert_eq!(state(&r, "w-1"), State::Blocked(Resume::Planning));
    assert_eq!(detail(&r, "w-1").as_deref(), Some("failed"));
    assert_eq!(r.notices.told(), vec![("w-1".to_string(), Blocked::Failed)]);
    assert_eq!(go(&r), 0);
    assert_eq!(go(&r), 0);
    assert_eq!(r.session.inner.starts().len(), 2);
    assert_eq!(r.notices.told().len(), 1);
    assert_eq!(r.store.plan_attempts("w-1").unwrap().failed, 2);
}

#[test]
fn a_steer_note_reaches_one_run_once() {
    let r = rig(
        "steer",
        Setup {
            script: vec![Step::Silent, Step::Silent],
            ..setup()
        },
    );
    seed(&r, "w-1", State::Queued);
    r.store
        .add_steer("w-1", "me", None, None, "mind the phone layout", 5)
        .unwrap();
    go(&r);
    r.clock.advance(60_000);
    go(&r);
    let sent = r.session.inner.sent();
    assert_eq!(sent.len(), 2);
    assert_eq!(sent[0].matches("mind the phone layout").count(), 1);
    assert_eq!(sent[1].matches("mind the phone layout").count(), 0);
}

#[test]
fn an_outside_author_keeps_the_spec_marked_outside() {
    let r = rig(
        "outside",
        Setup {
            author: "reporter",
            script: vec![Step::Pass(good())],
            ..setup()
        },
    );
    seed(&r, "w-1", State::Queued);
    go(&r);
    assert!(r.cards.opened()[0].1.outside);
    let run = r.store.runs_of_trigger("p:planner:plan:queued", 5).unwrap();
    let outputs = r.store.outputs_of_run(&run[0].id).unwrap();
    assert_eq!(outputs.len(), 2);
    assert!(outputs.iter().all(|o| o.trust == "outside"), "{outputs:?}");
}

#[test]
fn a_maintainer_authored_plan_is_kept_as_a_bot_output_with_its_markdown() {
    let r = rig(
        "bot-trust",
        Setup {
            script: vec![Step::Pass(good())],
            ..setup()
        },
    );
    seed(&r, "w-1", State::Queued);
    go(&r);
    let run = r.store.runs_of_trigger("p:planner:plan:queued", 5).unwrap();
    let outputs = r.store.outputs_of_run(&run[0].id).unwrap();
    let kinds: Vec<&str> = outputs.iter().map(|o| o.kind.as_str()).collect();
    assert!(
        kinds.contains(&"spec") && kinds.contains(&"report"),
        "{kinds:?}"
    );
    assert!(outputs.iter().all(|o| o.trust == "bot"));
    let report = outputs.iter().find(|o| o.kind == "report").unwrap();
    let text = String::from_utf8(r.outputs.read(&report.sha).unwrap()).unwrap();
    assert!(text.contains("Show the count in the row"));
}

#[test]
fn a_question_blocks_the_item_and_tells_once() {
    let r = rig(
        "question",
        Setup {
            script: vec![Step::Blocked],
            ..setup()
        },
    );
    seed(&r, "w-1", State::Queued);
    go(&r);
    assert_eq!(state(&r, "w-1"), State::Blocked(Resume::Planning));
    assert_eq!(detail(&r, "w-1").as_deref(), Some("question"));
    assert_eq!(
        r.notices.told(),
        vec![("w-1".to_string(), Blocked::Question)]
    );
    assert!(r.cards.opened().is_empty());
    assert_eq!(r.store.plan_attempts("w-1").unwrap().failed, 0);
}

#[test]
fn a_bad_spec_counts_as_a_failed_attempt() {
    let mut bad = good();
    bad["where"] = json!(["not/tracked.rs"]);
    let r = rig(
        "bad-spec",
        Setup {
            script: vec![Step::Pass(bad)],
            ..setup()
        },
    );
    seed(&r, "w-1", State::Queued);
    go(&r);
    assert_eq!(state(&r, "w-1"), State::Planning);
    assert!(r.cards.opened().is_empty());
    assert_eq!(r.store.plan_attempts("w-1").unwrap().failed, 1);
}

#[test]
fn a_session_that_never_reports_is_stopped_at_the_limit() {
    let r = rig(
        "limit-time",
        Setup {
            script: vec![Step::Pass(good())],
            ..setup()
        },
    );
    seed(&r, "w-1", State::Queued);
    r.session.script.lock().unwrap().clear();
    r.session.script.lock().unwrap().push_back(Step::Silent);
    go(&r);
    assert!(r.session.inner.events().contains(&"stop".to_string()));
    assert_eq!(r.store.plan_attempts("w-1").unwrap().failed, 1);
}

#[test]
fn a_card_that_cannot_open_sends_the_item_back_to_planning() {
    let r = rig(
        "card-fails",
        Setup {
            script: vec![Step::Pass(good())],
            ..setup()
        },
    );
    r.cards.failing(true);
    seed(&r, "w-1", State::Queued);
    go(&r);
    assert_eq!(state(&r, "w-1"), State::Planning);
    assert_eq!(r.store.plan_attempts("w-1").unwrap().failed, 1);
}

#[test]
fn the_usage_limit_parks_the_item_without_a_failure() {
    let r = rig("usage-limit", setup());
    seed(&r, "w-1", State::Queued);
    let limited = Arc::new(FakePlanSession::new(vec![Err(PlanError::Limit {
        resets_at: 11 * HOUR,
    })]));
    let github: Arc<dyn GitHub> = r.gh.clone();
    let recipe = Arc::new(PlanRecipe::new(PlanParts {
        github,
        session: limited,
        fences: r.fences.clone(),
        outputs: r.outputs.clone(),
        cards: r.cards.clone(),
        notices: r.notices.clone(),
        worktrees: Arc::new(FakeWorktrees(r._dir.0.join("data"))),
        hook_command: "notchling hook".to_string(),
    }));
    let d = dispatcher(&r.store, &r.clock, &r.switches, recipe);
    assert_eq!(d.tick().fired, 1);
    assert!(d.wait_idle(WAIT));
    assert_eq!(state(&r, "w-1"), State::Parked(Resume::Planning));
    assert_eq!(r.store.plan_attempts("w-1").unwrap().failed, 0);
}

#[test]
fn the_queue_turns_a_queued_issue_into_one_item_and_closes_it_when_unqueued() {
    let r = rig("queue", setup());
    let queue = PlanQueue::new(r.gh.clone());
    let outcome = queue.run(ctx(&r), CancelToken::new());
    assert_eq!(outcome, RecipeOutcome::Pass);
    let items = r.store.list_items(Some("p"), None).unwrap();
    assert_eq!(items.len(), 1);
    let item = &items[0];
    assert_eq!(item.state, State::Queued);
    assert_eq!(item.issue, Some(5));
    assert_eq!(item.origin, "issue");
    assert_eq!(item.kind, "bug");
    assert_eq!(item.dedupe_key.as_deref(), Some("issue:5"));
    assert_eq!(
        item.pinned_sha.as_deref(),
        Some(text_sha256(TITLE, BODY).as_str())
    );
    assert_eq!(item.title, TITLE);
    assert_eq!(queue.run(ctx(&r), CancelToken::new()), RecipeOutcome::Pass);
    assert_eq!(r.store.list_items(Some("p"), None).unwrap().len(), 1);
    assert_eq!(queue.tool(), "none");
}

#[test]
fn the_queue_reconciles_a_completed_filing_before_considering_new_items() {
    use crate::bots_build_ports::{BuildItem, Publish, PublishAction, PublishRequest};
    use crate::bots_publish::RealPublish;
    use crate::bots_publish_probe::tests::FakeKeys;
    use crate::switches::SwitchFlag;
    use notchling_engine::github::write::AppClient;
    use notchling_engine::github::write_fake::FakeWrite;

    let r = rig("queue-reconcile", setup());
    let mut item = WorkItem::new("w-filed", "p", "bug", TITLE, 1);
    item.organization = "personal".into();
    item.state = State::WaitingForYou(notchling_engine::bots::Ask::Issue);
    r.store.insert_item(&item).unwrap();
    let publisher = RealPublish::new(
        r.store.clone(),
        AppClient::new(Arc::new(FakeWrite::new("dtthaison/r"))),
        Arc::new(FakeKeys),
        [
            SwitchFlag::in_memory("bots", "", true),
            SwitchFlag::in_memory("vault", "", true),
        ],
        r._dir.0.clone(),
        Arc::new(|| 10 * HOUR),
    );
    let number = publisher
        .publish(PublishRequest {
            item: BuildItem {
                organization: item.organization.clone(),
                project: item.project.clone(),
                item: item.id.clone(),
                run: None,
            },
            repo: "dtthaison/r".into(),
            state: State::Proposed,
            attempt: 0,
            step: notchling_engine::bots::Detail::Publishing,
            ordinal: None,
            action: PublishAction::Issue {
                title: TITLE.into(),
                body: BODY.into(),
            },
        })
        .unwrap()
        .number
        .unwrap();
    assert_eq!(r.store.get_item(&item.id).unwrap().unwrap().issue, None);

    let gh = FakeGitHub::fake();
    gh.transport().ok(
        "repos/dtthaison/r/issues?labels=notchling:queued",
        &json!([{"number": number, "state": "open", "updated_at": T3,
            "labels": [{"name": QUEUED}], "title": TITLE, "body": BODY,
            "user": {"login": notchling_engine::bots::publish::APP_LOGIN}}])
        .to_string(),
        None,
    );
    let queue = PlanQueue::new(Arc::new(gh));
    assert_eq!(queue.run(ctx(&r), CancelToken::new()), RecipeOutcome::Pass);
    let items = r.store.list_items(Some("p"), None).unwrap();
    assert_eq!(items.len(), 1);
    assert_eq!(items[0].id, item.id);
    assert_eq!(items[0].issue, Some(number as i64));
}

#[test]
fn the_queue_closes_an_item_whose_issue_lost_the_label() {
    let r = rig("queue-close", setup());
    seed(&r, "w-1", State::Planning);
    let gone = FakeGitHub::fake();
    gone.transport().ok(
        "repos/dtthaison/r/issues?labels=notchling:queued",
        "[]",
        None,
    );
    gone.transport().ok(
        "repos/dtthaison/r/issues/5",
        &json!({"number": 5, "state": "open", "updated_at": T3, "labels": [],
            "title": TITLE, "body": BODY, "user": {"login": OWNER}})
        .to_string(),
        None,
    );
    let queue = PlanQueue::new(Arc::new(gone));
    assert_eq!(queue.run(ctx(&r), CancelToken::new()), RecipeOutcome::Pass);
    assert_eq!(state(&r, "w-1"), State::Closed);
    assert_eq!(detail(&r, "w-1").as_deref(), Some("unqueued"));
}

#[test]
fn the_planner_template_has_three_triggers_and_stays_off() {
    let planner = templates::planner();
    assert!(!planner.enabled);
    let triggers = planner.triggers("p", 0);
    assert_eq!(triggers.len(), 3);
    let events: Vec<&str> = triggers
        .iter()
        .filter_map(|t| match &t.kind {
            TriggerKind::Event { name } => Some(name.as_str()),
            _ => None,
        })
        .collect();
    assert_eq!(events, vec!["item.state:queued", "item.state:planning"]);
    let maintainer = templates::find("maintainer").unwrap();
    assert!(!maintainer.runs("planner"));
    assert!(!maintainer.enabled_bots().contains(&"planner"));
}

const T1_MS: i64 = 1_794_132_000_000;

#[test]
fn an_item_with_no_issue_is_blocked_once_and_does_not_run_again() {
    let r = rig("no-issue", setup());
    let mut item = WorkItem::new("w-1", "p", "bug", TITLE, 1);
    item.state = State::Queued;
    item.organization = "personal".to_string();
    r.store.insert_item(&item).unwrap();
    go(&r);
    assert!(matches!(state(&r, "w-1"), State::Blocked(_)));
    assert_eq!(detail(&r, "w-1").as_deref(), Some("no_issue"));
    assert_eq!(r.store.plan_attempts("w-1").unwrap().failed, 0);
    assert_eq!(go(&r), 0);
}

fn seed_closed(r: &Rig, id: &str, closed_ms: i64) {
    let mut item = WorkItem::new(id, "p", "bug", TITLE, 1);
    item.state = State::Closed;
    item.origin = "issue".to_string();
    item.organization = "personal".to_string();
    item.issue = Some(5);
    item.pinned_sha = Some(text_sha256(TITLE, BODY));
    item.dedupe_key = Some("issue:5".to_string());
    item.closed = Some(closed_ms);
    r.store.insert_item(&item).unwrap();
}

#[test]
fn an_issue_whose_item_was_closed_after_the_label_is_not_queued_again() {
    let r = rig("queue-rejected", setup());
    seed_closed(&r, "w-1", T1_MS + HOUR);
    let queue = PlanQueue::new(r.gh.clone());
    assert_eq!(queue.run(ctx(&r), CancelToken::new()), RecipeOutcome::Pass);
    assert_eq!(r.store.list_items(Some("p"), None).unwrap().len(), 1);
}

#[test]
fn an_issue_labeled_again_after_its_item_was_closed_is_queued_again() {
    let r = rig("queue-relabeled", setup());
    seed_closed(&r, "w-1", T1_MS - HOUR);
    let queue = PlanQueue::new(r.gh.clone());
    assert_eq!(queue.run(ctx(&r), CancelToken::new()), RecipeOutcome::Pass);
    assert_eq!(r.store.list_items(Some("p"), None).unwrap().len(), 2);
}

#[test]
fn a_github_outage_ends_the_run_offline_and_holds_the_trigger() {
    let r = rig(
        "offline",
        Setup {
            outage: vec![Error::Timeout],
            ..setup()
        },
    );
    seed(&r, "w-1", State::Queued);
    assert_eq!(go(&r), 1);
    assert_eq!(state(&r, "w-1"), State::Queued);
    assert!(r.notices.told().is_empty());
    assert_eq!(r.store.plan_attempts("w-1").unwrap().failed, 0);
    assert_eq!(r.store.plan_runs_since("p", 0).unwrap(), 0);
    assert_eq!(r.dispatcher.holds(), 1);
    assert_eq!(go(&r), 0);
    assert_eq!(r.session.inner.starts().len(), 0);
    r.clock.advance(61_000);
    assert_eq!(r.dispatcher.tick().resumed, 1);
    assert!(r.dispatcher.wait_idle(WAIT));
    assert_eq!(r.session.inner.starts().len(), 1);
    assert_eq!(r.dispatcher.holds(), 0);
}

#[test]
fn a_long_outage_backs_off_and_never_blocks_the_item() {
    let r = rig(
        "offline-long",
        Setup {
            outage: (0..9).map(|_| Error::Unavailable("gh")).collect(),
            ..setup()
        },
    );
    seed(&r, "w-1", State::Queued);
    assert_eq!(go(&r), 1);
    for _ in 0..8 {
        r.clock.advance(31 * 60_000);
        assert_eq!(r.dispatcher.tick().resumed, 1);
        assert!(r.dispatcher.wait_idle(WAIT));
    }
    assert_eq!(state(&r, "w-1"), State::Queued);
    assert!(r.notices.told().is_empty());
    assert_eq!(r.store.plan_runs_since("p", 0).unwrap(), 0);
}

#[test]
fn a_report_seen_with_a_stop_does_not_open_a_card() {
    let r = rig("cancel-first", setup());
    seed(&r, "w-1", State::Queued);
    let c = ctx(&r);
    let report = Report {
        run: c.run.id.clone(),
        item: "w-1".to_string(),
        outcome: "pass".to_string(),
        summary: String::new(),
        result_sha: None,
        question: None,
        choices: None,
        at: 1,
    };
    r.store.put_report(&report, "bot").unwrap();
    let cancel = CancelToken::new();
    cancel.cancel();
    let session = opened(1).unwrap();
    assert!(matches!(
        r.recipe.wait(&c, "w-1", &session, &cancel),
        super::Wait::Cancelled
    ));
}

#[test]
fn a_bot_the_filter_keeps_off_gets_no_run_even_with_a_trigger() {
    let r = rig("bot-off", setup());
    seed(&r, "w-1", State::Queued);
    r.dispatcher
        .bind_bot_filter(Arc::new(|bot| bot != "planner"));
    assert_eq!(go(&r), 0);
    assert_eq!(r.session.inner.starts().len(), 0);
    assert_eq!(state(&r, "w-1"), State::Queued);
}

#[test]
fn a_session_that_hung_on_a_usage_limit_parks_the_item_without_a_failure() {
    let r = rig(
        "limit-after-timeout",
        Setup {
            script: vec![Step::Hang],
            limit: Some(11 * HOUR),
            ..setup()
        },
    );
    seed(&r, "w-1", State::Queued);
    assert_eq!(go(&r), 1);
    assert_eq!(state(&r, "w-1"), State::Parked(Resume::Planning));
    assert_eq!(r.store.plan_attempts("w-1").unwrap().failed, 0);
}

#[test]
fn a_session_that_died_on_a_usage_limit_parks_the_item_without_a_failure() {
    let r = rig(
        "limit-after-gone",
        Setup {
            script: vec![Step::Silent],
            limit: Some(11 * HOUR),
            ..setup()
        },
    );
    seed(&r, "w-1", State::Queued);
    assert_eq!(go(&r), 1);
    assert_eq!(state(&r, "w-1"), State::Parked(Resume::Planning));
}

#[path = "bots_plan_shortcut_tests.rs"]
mod shortcut;
