use super::*;
use crate::bots_dispatch::{Dispatcher, Parts, JITTER_LOW_MS};
use crate::bots_job_limits::job_reading_of;
use crate::bots_plan_card_port::NoPlanCards;
use crate::bots_ports::{
    FakeClock, FixedJitter, NoAccount, NoCards, NoNotices, Reading, ToolLimits,
};
use crate::bots_real::file_reading_for;
use crate::bots_recipe::Recipes;
use crate::bots_review::poll::tests::{pulls, DIFF, PULLS, SHA_A, WAIT};
use crate::bots_review::poll::ReviewPoll;
use crate::bots_review::{ReviewHeads, BOT};
use crate::late_emit::Events;
use crate::switches::Switches;
use notchling_engine::delegate::pool::PoolAccount;
use notchling_engine::delegate::quota::{self, Detected, Pool, Quota, Window};
use notchling_engine::delegate::quota_switch::{ModelQuota, Progress};
use notchling_engine::limits::delegate_quota::Entry;
use notchling_events::{FieldValue, MemorySink, Salt};
use notchling_work::bots::outputs::OutputStore;
use notchling_work::bots::review_state::ProjectRepo;
use notchling_work::bots::templates::HEADS_RECIPE;
use notchling_work::bots::{
    BotStore, CatchUp, Follow, Grant, Instance, Level, Overlap, TemplateRef, Trigger, TriggerKind,
};
use notchling_work::github::{FakeGitHub, GitHub};

const START: i64 = 10 * 3_600_000;
const MINUTE: i64 = 60_000;
const ACTIVE_AGY: &str = "agy-in-use";
const MERGE: &str = r#"{"verdict":"merge","findings":[]}"#;
const HELIUM_REVIEWS: &str = r#"{"antigravity":{"picks":[
  {"model":"gemini-4-hydrogen","roles":[]},
  {"model":"gemini-helium","effort":"high","roles":["review"]}]}}"#;

fn seat(id: &str, active: bool, session: f64, week: f64) -> PoolAccount {
    PoolAccount {
        id: id.into(),
        label: format!("{id}@example.com"),
        active,
        reachable: true,
        session: Some(session),
        week: Some(week),
        ..PoolAccount::default()
    }
}

fn claude_accounts() -> Vec<PoolAccount> {
    vec![
        seat("main", true, 67.0, 46.0),
        seat("acct-1", false, 9.0, 20.0),
        seat("acct-2", false, 44.0, 68.0),
        seat("acct-3", false, 5.0, 100.0),
    ]
}

struct Daemon {
    quota_dir: PathBuf,
    claude: Mutex<Vec<PoolAccount>>,
    hits: Vec<Entry>,
}

impl Daemon {
    fn accounts(&self, accounts: Vec<PoolAccount>) {
        *self.claude.lock().unwrap() = accounts;
    }
}

impl LimitsGate for Daemon {
    fn reading(&self, _tool: &str) -> Option<Reading> {
        None
    }

    fn reading_for(
        &self,
        tool: &str,
        model: &str,
        _delegated: bool,
    ) -> Result<Option<ToolLimits>, NoAccount> {
        if notchling_engine::delegate::target::claims_account(tool) {
            let pool = self.claude.lock().unwrap().clone();
            let reading = job_reading_of(&pool, model, now_secs())?;
            return Ok(Some(ToolLimits {
                reading,
                stale: false,
                may_run_stale: false,
                known_hit: false,
            }));
        }
        let Some(tool) = Tool::from_name(tool) else {
            return Ok(None);
        };
        Ok(file_reading_for(
            &self.quota_dir,
            tool,
            model,
            &self.hits,
            Some(ACTIVE_AGY),
            now_secs(),
        ))
    }
}

fn now_secs() -> f64 {
    now_ms() as f64 / 1000.0
}

fn hit_on_the_account_in_use() -> Entry {
    let detected = Detected {
        label: "Week".into(),
        resets_in: Some(86_400.0),
    };
    Entry {
        id: 1,
        account: ACTIVE_AGY.into(),
        requested_model: Some("gemini-helium".into()),
        quota: ModelQuota::new(Tool::Agy, Some("gemini-helium"), &detected, now_secs()),
        progress: Progress::NoRoom { tried: Vec::new() },
        at: now_secs(),
        label: String::new(),
        unsaid: false,
    }
}

fn save_old_antigravity_reading(dir: &Path) {
    quota::save(
        dir,
        "antigravity",
        &Quota {
            fetched: now_secs() - 35.0 * 3_600.0,
            signed_in: true,
            reached: None,
            pools: vec![Pool {
                name: "Gemini Models".into(),
                windows: vec![Window {
                    label: "Week".into(),
                    percent: 0.0,
                    resets_at: None,
                    projected: false,
                }],
            }],
        },
    );
}

fn delegation(root: &Path, key: &str, value: Value) {
    let mut settings = Settings::open(&root.join("settings.json")).unwrap();
    settings.set(key, value).unwrap();
}

struct World {
    root: PathBuf,
    daemon: Arc<Daemon>,
    claude: Arc<FakeClaudeSpawner>,
    reviewer: Arc<RealReviewer>,
    store: Arc<BotStore>,
    dispatcher: Arc<Dispatcher>,
    poll: Arc<ReviewPoll>,
    clock: Arc<FakeClock>,
    make: MakeDeps,
}

impl Drop for World {
    fn drop(&mut self) {
        self.dispatcher.close();
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

fn agy_models() -> String {
    [
        "gemini-helium-high",
        "gemini-4-hydrogen-high",
        "gemini-4-hydrogen-medium",
        "gemini-4-argon-high",
        "gemini-4-carbon-high",
        "gemini-4-carbon-medium",
        "gemini-3.8-flash-high",
        "gemini-3.8-flash-medium",
    ]
    .map(|id| format!("{id}\t{id}\n"))
    .concat()
}

fn world() -> World {
    world_with(vec![hit_on_the_account_in_use()], agy_reply(MERGE))
}

fn world_with(hits: Vec<Entry>, agy: Arc<FakeAcpSpawner>) -> World {
    world_logging(hits, agy, None)
}

fn world_logging(hits: Vec<Entry>, agy: Arc<FakeAcpSpawner>, events: Option<Events>) -> World {
    let root = temp_dir();
    delegation(&root, "delegateCodex", json!(false));
    delegation(
        &root,
        "costPicks",
        json!("judge.antigravity=gemini-helium high; code.antigravity=gemini-helium high"),
    );
    std::fs::write(root.join("catalog.json"), HELIUM_REVIEWS).unwrap();
    delegation(
        &root,
        "delegateClaudeAccounts",
        json!(["acct-1", "acct-2", "acct-3"]),
    );
    let quota_dir = root.join("quota");
    save_old_antigravity_reading(&quota_dir);
    let daemon = Arc::new(Daemon {
        quota_dir,
        claude: Mutex::new(claude_accounts()),
        hits,
    });
    let claude = Arc::new(FakeClaudeSpawner::new());
    let made = folders(&root);
    let agy_bin = root.join("fake-agy").to_string_lossy().into_owned();
    let claude_bin = root.join("fake-claude");
    let listed = agy_models();
    let spawner = claude.clone();
    let codex_bin = root.join("fake-codex");
    let codex = Arc::new(FakeClaudeSpawner::new());
    let make: MakeDeps = Arc::new(move |stop| {
        let mut deps = real::deps(&made, stop);
        deps.codex_binary = codex_bin.is_file().then(|| codex_bin.clone());
        deps.codex = codex.clone();
        deps.agy_binary = Some(agy_bin.clone());
        deps.agy = agy.clone();
        deps.claude_binary = Some(claude_bin.clone());
        deps.claude = spawner.clone();
        let listed = listed.clone();
        deps.capture = Arc::new(move |_, _| Some(listed.clone()));
        deps
    });
    let reviewer = Arc::new(
        RealReviewer::with_deps(folders(&root), make.clone(), root.join("work"))
            .with_account(claude_call())
            .with_limits(daemon.clone()),
    );
    let store = Arc::new(BotStore::in_memory_for_tests());
    store
        .set_project_repo(&ProjectRepo {
            project: "p1".into(),
            repo: "octo/hello".into(),
            root: root.join("hello").to_string_lossy().into_owned(),
            trusted: Vec::new(),
        })
        .unwrap();
    store
        .upsert_instance(&Instance {
            bot: BOT.into(),
            project: "p1".into(),
            organization: "personal".into(),
            level: Level::Active,
            follow: Follow::Pin,
            template: TemplateRef {
                id: "reviewer".into(),
                version: 1,
                hash: "h".into(),
            },
        })
        .unwrap();
    store
        .upsert_grant(&Grant {
            bot: BOT.into(),
            project: "p1".into(),
            tools: Vec::new(),
            paths: Vec::new(),
            network: Vec::new(),
            commands: Vec::new(),
            card_id: "c1".into(),
            expires_at: 1 << 50,
        })
        .unwrap();
    store
        .add_trigger(&Trigger {
            id: "heads".into(),
            bot: BOT.into(),
            project: "p1".into(),
            kind: TriggerKind::Manual,
            recipe: HEADS_RECIPE.into(),
            active_hours: None,
            overlap: Overlap::Skip,
            catch_up: CatchUp::Merge,
            budget_share: 0,
            on: true,
            since: 0,
        })
        .unwrap();
    let github = Arc::new(FakeGitHub::fake());
    github
        .transport()
        .ok(PULLS, &pulls(SHA_A), Some("W/\"e1\""));
    github.transport().ok(&format!("{PULLS}/7"), DIFF, None);
    let reads: Arc<dyn GitHub> = github;
    let heads = Arc::new(ReviewHeads::new(
        reads,
        reviewer.clone(),
        Arc::new(OutputStore::new(&root)),
    ));
    let switches = Arc::new(Switches::off());
    let clock = FakeClock::at(START);
    let dispatcher = Dispatcher::new(Parts {
        store: store.clone(),
        clock: clock.clone(),
        limits: daemon.clone(),
        recipes: Arc::new(Recipes::new().with(heads)),
        notices: Arc::new(NoNotices),
        cards: Arc::new(NoCards),
        plans: Arc::new(NoPlanCards),
        jitter: Arc::new(FixedJitter(2 * JITTER_LOW_MS)),
        switches: switches.clone(),
        events,
    });
    switches.bots.set(true);
    let poll = ReviewPoll::new(store.clone(), &dispatcher);
    World {
        root,
        daemon,
        claude,
        reviewer,
        store,
        dispatcher,
        poll,
        clock,
        make,
    }
}

impl World {
    fn tick(&self, at: i64) -> Vec<String> {
        self.clock.set(at);
        let started = self.poll.tick(at);
        assert!(self.dispatcher.wait_idle(WAIT), "the run ends in time");
        started
    }

    fn held(&self) -> Option<(i64, String)> {
        let triggers = self.store.list_triggers(BOT, "p1").unwrap();
        self.dispatcher
            .hold_of(&triggers[0])
            .map(|(at, why)| (at, why.to_string()))
    }

    fn reviewed(&self) -> bool {
        self.store.last_reviewed_ms("p1").unwrap().is_some()
    }
}

fn helium_error(message: &'static str) -> Arc<FakeAcpSpawner> {
    agy_spawner_offering("gemini-helium", move |h, m| {
        h.push(&json!({"jsonrpc": "2.0", "id": m["id"],
            "error": {"code": -32000, "message": message}}));
    })
}

#[test]
fn the_reviewer_starts_on_a_claude_helper_when_the_antigravity_account_in_use_is_out() {
    let w = world();
    w.claude.push(claude_reply(MERGE));
    let started = w.tick(START);
    assert_eq!(started, vec!["p1".to_string()], "held: {:?}", w.held());
    assert_eq!(w.held(), None);
    assert_eq!(w.claude.specs().len(), 1, "{:?}", w.reviewer.take_note());
    assert!(w.reviewed());
}

const OFF_CODEX: &str = "Codex: Turned off in Settings → Delegation.";
const AGY_OUT: &str = "Antigravity: The tool's usage limit is reached.";

#[test]
fn a_hold_from_before_the_accounts_are_read_ends_at_the_next_tick_with_room() {
    let w = world();
    w.daemon.accounts(Vec::new());
    assert!(w.tick(START).is_empty());
    let none = format!("{AGY_OUT} Claude: No free account is available. {OFF_CODEX}");
    assert_eq!(w.held(), Some((START, none)));

    w.daemon.accounts(claude_accounts());
    w.claude.push(claude_reply(MERGE));
    assert_eq!(w.tick(START + MINUTE), vec!["p1".to_string()]);
    assert_eq!(w.held(), None);
    assert_eq!(w.claude.specs().len(), 1);
    assert!(w.reviewed());
}

#[test]
fn a_held_reviewer_names_every_tool_and_why_and_keeps_to_the_limits() {
    let w = world();
    w.daemon.accounts(vec![
        seat("main", true, 67.0, 46.0),
        seat("acct-1", false, 60.0, 20.0),
        seat("acct-3", false, 5.0, 100.0),
    ]);
    assert!(w.tick(START).is_empty());
    let five = "Claude: The 5-hour usage limit reached 60%.";
    let said = format!("{AGY_OUT} {five} {OFF_CODEX}");
    assert_eq!(w.held(), Some((START, said)));

    w.daemon.accounts(vec![
        seat("main", true, 67.0, 46.0),
        seat("acct-2", false, 44.0, 70.0),
    ]);
    assert!(w.tick(START + MINUTE).is_empty());
    let week = "Claude: The weekly usage limit reached 70%.";
    let said = format!("{AGY_OUT} {week} {OFF_CODEX}");
    let held = w.held();
    assert_eq!(held, Some((START, said)));
    assert!(!held.unwrap().1.contains('@'));
    assert!(w.claude.specs().is_empty());
    assert!(!w.reviewed());
}

#[test]
fn a_tool_switched_on_in_settings_ends_the_hold_at_the_next_tick() {
    let w = world();
    delegation(&w.root, "delegateClaude", json!(false));
    assert!(w.tick(START).is_empty());
    let off = "Claude: Turned off in Settings → Delegation.";
    let said = w.held().expect("held").1;
    assert!(said.contains(off) && said.contains(OFF_CODEX), "{said}");

    delegation(&w.root, "delegateClaude", json!(true));
    w.claude.push(claude_reply(MERGE));
    assert_eq!(w.tick(START + MINUTE), vec!["p1".to_string()]);
    assert_eq!(w.held(), None);
    assert!(w.reviewed());
}

#[test]
fn a_held_reviewer_says_when_no_claude_account_may_do_delegated_work() {
    let w = world();
    delegation(&w.root, "delegateClaudeAccounts", json!([]));
    assert!(w.tick(START).is_empty());
    let said = w.held().expect("held").1;
    let none = "Claude: No model or account is set up to review with it.";
    assert!(said.contains(none), "{said}");
    assert!(w.claude.specs().is_empty());
}

impl World {
    fn release(&self, at: i64) {
        self.clock.set(at);
        self.dispatcher.tick();
        assert!(self.dispatcher.wait_idle(WAIT), "the run ends in time");
    }
}

#[test]
fn claude_failures_beside_a_skipped_tool_do_not_give_up_the_pull_request() {
    let w = world();
    for _ in 0..2 {
        w.claude.push(FakeRun::ok(&[]).exiting(1));
    }
    w.tick(START);
    w.tick(START + 2 * DEFAULT_WAIT_MS);
    w.release(now_ms() + 3 * DEFAULT_WAIT_MS);
    assert!(!w.store.has_head_review("p1", SHA_A).unwrap());
    assert_eq!(w.claude.specs().len(), 2);
    let said = w.held().expect("held").1;
    assert_eq!(said, "The model's usage limit was reached.");

    w.claude.push(claude_reply(MERGE));
    w.release(now_ms() + 6 * DEFAULT_WAIT_MS);
    assert!(w.reviewed());
}

#[test]
fn a_review_that_keeps_failing_beside_a_skipped_tool_is_given_up_after_three_tries() {
    let w = world_with(Vec::new(), helium_error("the server closed"));
    w.daemon.accounts(Vec::new());
    w.tick(START);
    w.release(now_ms() + 2 * DEFAULT_WAIT_MS);
    assert!(!w.store.has_head_review("p1", SHA_A).unwrap());

    w.release(now_ms() + 4 * DEFAULT_WAIT_MS);
    assert!(w.store.has_head_review("p1", SHA_A).unwrap());
    assert!(w.claude.specs().is_empty());
}

#[test]
fn a_run_parked_on_a_long_limit_looks_at_every_tool_again_within_the_hour() {
    let out = agy_spawner_offering("gemini-helium", |h, m| {
        h.push(&json!({"jsonrpc": "2.0", "id": m["id"],
            "error": {"code": -32000, "message": "Individual quota reached. Resets in 5d"}}));
    });
    let w = world_with(Vec::new(), out);
    delegation(&w.root, "delegateClaude", json!(false));
    w.tick(START);
    assert!(!w.reviewed());
    let limited = "The model's usage limit was reached.".to_string();
    assert_eq!(w.held(), Some((START, limited)));

    let later = now_ms() + 2 * DEFAULT_WAIT_MS;
    w.release(later);
    let off = "Claude: Turned off in Settings → Delegation.";
    let said = w.held().expect("held").1;
    let each = said.starts_with("Antigravity: ") && said.contains(OFF_CODEX);
    assert!(each && said.contains(off), "{said}");

    delegation(&w.root, "delegateClaude", json!(true));
    w.claude.push(claude_reply(MERGE));
    w.release(later + MINUTE);
    assert!(w.reviewed(), "{:?}", w.held());
}

#[test]
fn claude_turned_off_in_models_and_costs_is_not_started_from_the_kept_list() {
    let w = world();
    w.daemon.accounts(Vec::new());
    assert!(w.tick(START).is_empty());
    delegation(&w.root, "costClaude", json!(false));
    w.daemon.accounts(claude_accounts());
    w.claude.push(claude_reply(MERGE));
    assert!(w.tick(START + MINUTE).is_empty());
    assert!(w.claude.specs().is_empty());
}

fn held_on(helper: PoolAccount) -> String {
    let w = world();
    let in_use = PoolAccount {
        reachable: false,
        ..seat("main", true, 67.0, 46.0)
    };
    w.daemon.accounts(vec![in_use, helper]);
    assert!(w.tick(START).is_empty());
    w.held().expect("held").1
}

#[test]
fn a_hold_says_a_claude_account_needs_signing_in_and_not_that_a_limit_was_reached() {
    let said = held_on(PoolAccount {
        login_failed: true,
        ..seat("acct-1", false, 10.0, 10.0)
    });
    let why = "Claude: An account needs signing in again.";
    assert!(said.contains(why) && !said.contains("60%"), "{said}");
}

#[test]
fn a_hold_says_a_claude_account_has_a_recorded_limit_however_low_its_figures() {
    let hit = ModelQuota {
        out: quota::Out {
            pool: "Claude Code".to_string(),
            what: "limit".to_string(),
            resets_at: Some(now_secs() + 86_400.0),
        },
        model: None,
        expires_at: now_secs() + 86_400.0,
        recorded_at: None,
    };
    let said = held_on(PoolAccount {
        hits: vec![hit],
        ..seat("acct-1", false, 10.0, 10.0)
    });
    let why = "Claude: An account reached a usage limit that hasn't reset yet.";
    assert!(said.contains(why) && !said.contains("60%"), "{said}");
}

#[test]
fn a_refusal_the_poll_used_to_drop_is_recorded_once_with_its_reason() {
    let sink = Arc::new(MemorySink::new());
    let events = Events::fixed(sink.clone(), Salt([3; 32]));
    let w = world_logging(Vec::new(), agy_reply(MERGE), Some(events));
    let said = || -> Vec<&'static str> {
        let logged = sink.events();
        let why = logged.iter().filter_map(|e| match e.fields.get("why") {
            Some(FieldValue::Name(why)) => Some(*why),
            _ => None,
        });
        why.collect()
    };
    w.store.set_paused(Some("p1"), true).unwrap();
    for minute in 0..3 {
        assert!(w.tick(START + minute * MINUTE).is_empty());
    }
    assert_eq!(said(), ["paused"]);

    w.store.set_paused(Some("p1"), false).unwrap();
    assert!(w.store.set_trigger_on("heads", false).unwrap());
    assert!(w.tick(START + 4 * MINUTE).is_empty());
    assert_eq!(said(), ["paused", "no_trigger"]);
}

#[path = "verify_room_tests.rs"]
mod verifier;

#[path = "build_room_tests.rs"]
mod builder;
