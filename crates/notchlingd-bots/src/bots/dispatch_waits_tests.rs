use super::*;
use crate::acting_ops_tests::FakeRoom;
use crate::bots_dispatch::{Parts, CARDS_OPEN, JITTER_LOW_MS};
use crate::bots_ops::BotsOps;
use crate::bots_plan_card_port::NoPlanCards;
use crate::bots_ports::{Cards, FakeClock, FixedJitter, LimitsGate, Reading};
use crate::bots_real::{InboxNotices, LEVEL_PREFIX, WAIT_PREFIX};
use crate::bots_recipe::{FakeRecipe, RecipeOutcome, Recipes, Script};
use crate::consent_testkit::app_caller;
use crate::inbox_ops::InboxOps;
use crate::late_emit::Events;
use crate::limits_ops_tests::TempDir;
use crate::op_group::OpGroup;
use crate::switches::Switches;
use notchling_engine::inbox::{ActionId, Item, State as Shown};
use notchling_engine::limits::text::{clock, Zone};
use notchling_events::{FieldValue, MemorySink, Salt};
use notchling_local_api::ops;
use notchling_work::bots::templates;
use notchling_work::bots::{
    BotStore, Follow, Grant, Level, Outcome, Run, State, TemplateRef, TriggerKind, WorkItem,
};
use serde_json::{json, Value};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

const MINUTE: i64 = 60_000;
const HOUR: i64 = 60 * MINUTE;
const START: i64 = 1_000 * HOUR;
const FAR: i64 = 1 << 50;
const WAIT: Duration = Duration::from_secs(10);

struct Usage(Mutex<Option<Reading>>);

impl Usage {
    fn set(&self, reading: Option<Reading>) {
        *self.0.lock().unwrap() = reading;
    }
}

impl LimitsGate for Usage {
    fn reading(&self, _tool: &str) -> Option<Reading> {
        *self.0.lock().unwrap()
    }
}

#[derive(Default)]
struct Open(AtomicUsize);

impl Cards for Open {
    fn open(&self) -> usize {
        self.0.load(Ordering::SeqCst)
    }
}

struct Rig {
    dir: TempDir,
    store: Arc<BotStore>,
    now: Arc<FakeClock>,
    usage: Arc<Usage>,
    cards: Arc<Open>,
    switches: Arc<Switches>,
    inbox: Arc<InboxOps>,
    logged: Arc<MemorySink>,
    dispatcher: Arc<Dispatcher>,
}

fn five_hour(resets_at: i64) -> Option<Reading> {
    Some(Reading {
        five_hour: Some(61.0),
        five_hour_resets_at: Some((resets_at / 1000) as f64),
        ..Reading::room()
    })
}

fn weekly() -> Option<Reading> {
    Some(Reading {
        weekly: Some(71.0),
        ..Reading::room()
    })
}

fn rig(scripts: Vec<Script>) -> Rig {
    let dir = TempDir::new("bot-waits");
    let store = Arc::new(BotStore::open(&dir.path("db")).unwrap());
    let inbox = InboxOps::new(dir.path("inbox"), Arc::new(FakeRoom::default()));
    let now = FakeClock::at(START);
    let usage = Arc::new(Usage(Mutex::new(Some(Reading::room()))));
    let cards = Arc::new(Open::default());
    let switches = Arc::new(Switches::off());
    switches.bots.set(true);
    let logged = Arc::new(MemorySink::new());
    let recipe = FakeRecipe::new(templates::PLAN_RECIPE, scripts);
    let dispatcher = Dispatcher::new(Parts {
        store: store.clone(),
        clock: now.clone(),
        limits: usage.clone(),
        recipes: Arc::new(Recipes::new().with(recipe)),
        notices: Arc::new(InboxNotices::new(inbox.clone())),
        cards: cards.clone(),
        plans: Arc::new(NoPlanCards),
        jitter: Arc::new(FixedJitter(JITTER_LOW_MS)),
        switches: switches.clone(),
        events: Some(Events::fixed(logged.clone(), Salt([3; 32]))),
    });
    dispatcher.listen();
    let r = Rig {
        dir,
        store,
        now,
        usage,
        cards,
        switches,
        inbox,
        logged,
        dispatcher,
    };
    r.planner("p");
    r
}

impl Rig {
    fn db(&self) -> rusqlite::Connection {
        let file = self.dir.path("db").join(notchling_engine::store::DB_NAME);
        rusqlite::Connection::open(file).unwrap()
    }

    fn planner(&self, project: &str) {
        self.store
            .upsert_instance(&Instance {
                bot: "planner".to_string(),
                project: project.to_string(),
                organization: "personal".to_string(),
                level: Level::Active,
                follow: Follow::Pin,
                template: TemplateRef {
                    id: "maintainer".to_string(),
                    version: 1,
                    hash: "h".to_string(),
                },
            })
            .unwrap();
        self.store
            .upsert_grant(&Grant {
                bot: "planner".to_string(),
                project: project.to_string(),
                tools: Vec::new(),
                paths: Vec::new(),
                network: Vec::new(),
                commands: Vec::new(),
                card_id: format!("c-{project}"),
                expires_at: FAR,
            })
            .unwrap();
        for t in templates::planner().triggers(project, 0) {
            if matches!(t.kind, TriggerKind::Event { .. }) {
                self.store.add_trigger(&t).unwrap();
            }
        }
    }

    fn accept(&self, id: &str, project: &str) {
        let mut item = WorkItem::new(id, project, "bug", "Fix it", 1);
        item.state = State::Queued;
        item.organization = "personal".to_string();
        self.store.insert_item(&item).unwrap();
    }

    fn after(&self, ms: i64) -> u32 {
        self.now.advance(ms);
        let report = self.dispatcher.tick();
        assert!(self.dispatcher.wait_idle(WAIT));
        report.fired + report.resumed
    }

    fn told(&self) -> Vec<Item> {
        let mut items = self.inbox.own_items();
        items.retain(|i| i.id.starts_with(WAIT_PREFIX));
        items
    }

    fn open(&self) -> Vec<Item> {
        let mut items = self.told();
        items.retain(|i| i.state == Shown::Open);
        items
    }

    fn says(&self, op: &str, args: Value) -> Value {
        let c = crate::setup_testkit::cards("waits");
        let now = self.now.clone();
        let group = BotsOps::new(
            self.store.clone(),
            c.consent.clone(),
            self.switches.bots.clone(),
            Arc::new(move || crate::bots_ports::Clock::now_ms(&*now)),
        );
        group.bind_dispatcher(&self.dispatcher);
        group.call(&app_caller(), op, &args).unwrap()
    }
}

#[test]
fn work_that_waits_an_hour_is_told_once_until_it_goes_on() {
    let r = rig(vec![Script::Finish(RecipeOutcome::Pass); 2]);
    let resets = START + 4 * HOUR;
    r.usage.set(five_hour(resets));
    assert_eq!(r.after(0), 0);
    r.accept("w-1", "p");
    assert_eq!(r.after(5 * HOUR), 0);
    assert!(r.told().is_empty(), "nothing waited before");
    r.accept("w-2", "p");
    assert_eq!(r.after(59 * MINUTE), 0);
    assert!(r.told().is_empty(), "not yet an hour");

    let resets = START + 9 * HOUR;
    r.usage.set(five_hour(resets));
    r.after(MINUTE);
    let open = r.open();
    assert_eq!(open.len(), 1, "{open:?}");
    let now = (START + 6 * HOUR) as f64 / 1000.0;
    let at = clock(resets as f64 / 1000.0, now, Zone::LOCAL);
    for part in [
        "5-hour",
        "w-1 in p",
        "notchling work show w-1",
        "1 more",
        &at,
    ] {
        assert!(open[0].detail.contains(part), "{part}: {}", open[0].detail);
    }
    for _ in 0..3 {
        r.after(30 * MINUTE);
        let still = r.told();
        assert_eq!(still.len(), 1, "no second notice");
        assert_eq!(still[0].created_ms, open[0].created_ms);
    }

    r.usage.set(Some(Reading::room()));
    assert_eq!(r.after(MINUTE), 2);
    assert!(r.open().is_empty(), "the work goes on");
    assert_eq!(r.dispatcher.wait_of("w-1"), None);
}

#[test]
fn the_next_notice_comes_after_a_day_or_with_another_reason() {
    let r = rig(Vec::new());
    r.accept("w-1", "p");
    r.usage.set(five_hour(START));
    r.after(0);
    r.after(HOUR);
    let first = r.open();
    assert_eq!(first.len(), 1);
    r.inbox
        .resolve(&first[0].id, Shown::Answered, Some(ActionId::Done), None);
    r.after(22 * HOUR);
    assert!(r.open().is_empty(), "read once, quiet for a day");

    r.usage.set(weekly());
    r.after(MINUTE);
    let other = r.open();
    assert_eq!(other.len(), 1, "{other:?}");
    assert!(other[0].detail.contains("weekly"), "{}", other[0].detail);
    assert_ne!(other[0].id, first[0].id);

    r.usage.set(five_hour(START));
    r.after(HOUR);
    assert!(r.open().is_empty(), "not yet a day after the first");
    r.after(HOUR);
    let again = r.open();
    assert_eq!(again.len(), 1, "{again:?}");
    assert_eq!(again[0].id, first[0].id);
    assert!(again[0].created_ms >= first[0].created_ms + DAY_MS);
}

#[test]
fn a_full_day_of_plans_and_open_cards_are_told_and_an_own_notice_is_not_doubled() {
    let r = rig(Vec::new());
    r.accept("w-1", "p");
    r.cards.0.store(CARDS_OPEN, Ordering::SeqCst);
    r.after(0);
    r.after(HOUR);
    assert!(r.open()[0].detail.contains("bot cards"));
    r.cards.0.store(0, Ordering::SeqCst);

    for n in 0..crate::bots_dispatch::items::PLAN_DAILY_CAP {
        let run = Run {
            id: format!("seed-{n}"),
            item: None,
            trigger: Some(templates::planner().triggers("p", 0)[0].id.clone()),
            machine: "local".into(),
            tool: "claude".into(),
            model: String::new(),
            idem_key: format!("plan:other-{n}:0"),
            started: START + HOUR,
            ended: None,
            outcome: None,
        };
        r.store.start_run(&run).unwrap();
        r.store
            .end_run(&run.id, run.started, Outcome::Pass)
            .unwrap();
    }
    r.after(MINUTE);
    let open = r.open();
    assert_eq!(open.len(), 1, "{open:?}");
    assert!(open[0].detail.contains("daily limit"), "{open:?}");

    r.usage.set(None);
    r.after(DAY_MS);
    r.after(2 * HOUR);
    assert!(r.open().is_empty(), "usage that can't be read has its own");
    assert_eq!(r.dispatcher.wait_of("w-1").unwrap().why, Why::NoReading);
}

#[test]
fn the_notice_is_taken_back_when_the_bots_are_switched_off() {
    let r = rig(Vec::new());
    r.accept("w-1", "p");
    r.usage.set(weekly());
    r.after(0);
    r.after(HOUR);
    assert_eq!(r.open().len(), 1);
    r.switches.bots.set(false);
    r.after(1);
    assert!(r.open().is_empty());
    assert_eq!(r.dispatcher.wait_of("w-1"), None);
}

#[test]
fn a_plan_that_hit_the_limit_says_so_when_its_reset_did_not_let_it_go_on() {
    let hit = START + 2 * HOUR;
    let r = rig(vec![Script::Finish(RecipeOutcome::LimitHit {
        resets_at: hit,
    })]);
    r.accept("w-1", "p");
    assert_eq!(r.after(0), 1);
    r.accept("w-2", "p");
    r.after(MINUTE);
    let held = r.dispatcher.wait_of("w-2").unwrap();
    assert_eq!(held.until, Some(hit + JITTER_LOW_MS));
    r.after(HOUR);
    assert!(r.open().is_empty(), "the limit has its own notice");

    r.usage.set(weekly());
    r.after(HOUR);
    let open = r.open();
    assert_eq!(open.len(), 1, "{open:?}");
    assert!(open[0].detail.contains("w-1 in p"), "{}", open[0].detail);
    assert!(open[0].detail.contains("weekly"), "{}", open[0].detail);
}

#[test]
fn both_commands_give_the_reason_at_once() {
    let r = rig(Vec::new());
    r.accept("w-1", "p");
    let work = || r.says(ops::WORK_GET, json!({"id": "w-1"}));
    let bot = || r.says(ops::BOTS_GET, json!({"bot": "planner", "project": "p"}));
    for reply in [work(), bot()] {
        assert!(reply.get("heldReason").is_none(), "{reply}");
    }
    let resets = START + 4 * HOUR;
    r.usage.set(five_hour(resets));
    r.after(0);
    for reply in [work(), bot()] {
        assert_eq!(reply["heldSinceMs"], START, "{reply}");
        assert_eq!(reply["heldReason"], Why::FiveHour.plain(), "{reply}");
        assert_eq!(reply["heldUntilMs"], resets, "{reply}");
    }
}

#[test]
fn a_bot_with_an_unknown_level_stays_off_and_is_reported_while_the_others_run() {
    let r = rig(vec![Script::Finish(RecipeOutcome::Pass); 2]);
    r.planner("q");
    r.accept("w-1", "p");
    r.accept("w-2", "q");
    r.db()
        .execute(
            "UPDATE bot_instances SET level = '' WHERE project = 'p'",
            [],
        )
        .unwrap();
    let levels = || {
        let mut items = r.inbox.own_items();
        items.retain(|i| i.id.starts_with(LEVEL_PREFIX));
        items
    };
    assert_eq!(r.after(0), 1);
    let told = levels();
    assert_eq!(told.len(), 1, "{told:?}");
    assert!(told[0].title.contains("in p "), "{}", told[0].title);
    assert!(told[0].detail.contains("planner"), "{}", told[0].detail);
    let fix = "Set its level again with notchling bot level.";
    assert!(told[0].detail.ends_with(fix), "{}", told[0].detail);
    r.after(MINUTE);
    assert_eq!(levels(), told);
    r.store
        .set_level(Some("planner"), "p", Level::Active)
        .unwrap();
    r.after(MINUTE);
    assert!(levels().is_empty());
}

#[test]
fn first_triggers_that_cannot_be_saved_are_logged_and_given_the_next_time() {
    let r = rig(Vec::new());
    let chosen = ["builder".to_string()];
    let template = templates::find("maintainer").unwrap();
    for (builder, _) in template.instances("p", "personal", &chosen) {
        r.store.upsert_instance(&builder).unwrap();
    }
    let given = || r.store.list_triggers("builder", "p").unwrap().len();
    let failed = || {
        let events = r.logged.events();
        let is = |field: Option<&FieldValue>, name: &str| matches!(field, Some(FieldValue::Name(n)) if *n == name);
        let steps = events
            .iter()
            .filter(|e| is(e.fields.get("step"), "failed") && is(e.fields.get("why"), "store"));
        steps.count()
    };
    r.db()
        .execute_batch(
            "CREATE TRIGGER no_room BEFORE INSERT ON bot_triggers
             BEGIN SELECT RAISE(FAIL, 'no room'); END;",
        )
        .unwrap();
    r.dispatcher.reconcile();
    assert_eq!((given(), failed()), (0, 1));

    r.db().execute_batch("DROP TRIGGER no_room").unwrap();
    r.dispatcher.reconcile();
    assert_eq!(given(), templates::builder().triggers("p", 0).len());
    assert_eq!(failed(), 1);
}
