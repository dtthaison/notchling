use crate::bots_dispatch::{Dispatcher, Parts, Why, JITTER_LOW_MS};
use crate::bots_plan_card_port::NoPlanCards;
use crate::bots_ports::{Cards, Clock, FakeClock, FixedJitter, LimitsGate, Notices, Reading};
use crate::bots_recipe::{FakeRecipe, RecipeOutcome, Recipes, Script};
use crate::switches::Switches;
use notchling_work::bots::{
    BotStore, CatchUp, EventKind, Follow, Grant, Instance, Level, Outcome, Overlap, Resume, Run,
    State, TemplateRef, Trigger, TriggerKind, WorkItem,
};
use std::collections::HashMap;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

const HOUR: i64 = 3_600_000;
const FAR: i64 = 1 << 50;
const WAIT: Duration = Duration::from_secs(10);

#[derive(Default)]
struct Limits {
    readings: Mutex<HashMap<String, Option<Reading>>>,
    flip: Mutex<Option<Arc<crate::switches::SwitchFlag>>>,
}

impl Limits {
    fn set(&self, tool: &str, reading: Reading) {
        self.readings
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(tool.to_string(), Some(reading));
    }

    fn lose(&self, tool: &str) {
        self.readings
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(tool.to_string(), None);
    }
}

impl LimitsGate for Limits {
    fn reading(&self, tool: &str) -> Option<Reading> {
        let flip = self.flip.lock().unwrap_or_else(|e| e.into_inner()).take();
        if let Some(flag) = flip {
            flag.set(false);
        }
        self.readings
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(tool)
            .copied()
            .flatten()
    }
}

#[derive(Default)]
struct Told(
    Mutex<Vec<(String, i64, usize)>>,
    Mutex<Vec<(String, i64)>>,
    Mutex<Vec<(String, String, bool)>>,
);

impl Told {
    fn grants(&self) -> Vec<(String, String, bool)> {
        self.2.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    fn unreadable(&self) -> usize {
        self.1.lock().unwrap_or_else(|e| e.into_inner()).len()
    }

    fn count(&self) -> usize {
        self.0.lock().unwrap_or_else(|e| e.into_inner()).len()
    }
}

impl Notices for Told {
    fn unreadable(&self, tool: &str, day: i64) {
        self.1
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push((tool.to_string(), day));
    }

    fn grant_ending(&self, bot: &str, project: &str, _card: &str, today: bool) {
        self.2.lock().unwrap_or_else(|e| e.into_inner()).push((
            bot.to_string(),
            project.to_string(),
            today,
        ));
    }

    fn limit_reached(&self, tool: &str, _day: i64, resets_at: i64, parked: usize) {
        self.0.lock().unwrap_or_else(|e| e.into_inner()).push((
            tool.to_string(),
            resets_at,
            parked,
        ));
    }
}

#[derive(Default)]
struct OpenCards(AtomicUsize);

impl Cards for OpenCards {
    fn open(&self) -> usize {
        self.0.load(Ordering::SeqCst)
    }
}

struct Rig {
    store: Arc<BotStore>,
    pub clock: Arc<FakeClock>,
    switches: Arc<Switches>,
    limits: Arc<Limits>,
    told: Arc<Told>,
    cards: Arc<OpenCards>,
    dispatcher: Arc<Dispatcher>,
}

fn rig(recipes: Recipes) -> Rig {
    let store = Arc::new(BotStore::in_memory_for_tests());
    let clock = FakeClock::at(10 * HOUR);
    let switches = Arc::new(Switches::off());
    let limits = Arc::new(Limits::default());
    limits.set("claude", Reading::room());
    let told = Arc::new(Told::default());
    let cards = Arc::new(OpenCards::default());
    let dispatcher = Dispatcher::new(Parts {
        store: store.clone(),
        clock: clock.clone(),
        limits: limits.clone(),
        recipes: Arc::new(recipes),
        notices: told.clone(),
        cards: cards.clone(),
        plans: Arc::new(NoPlanCards),
        jitter: Arc::new(FixedJitter(2 * JITTER_LOW_MS)),
        switches: switches.clone(),
        events: None,
    });
    dispatcher.listen();
    Rig {
        store,
        clock,
        switches,
        limits,
        told,
        cards,
        dispatcher,
    }
}

fn instance(project: &str) -> Instance {
    Instance {
        bot: "reviewer".to_string(),
        project: project.to_string(),
        organization: "personal".to_string(),
        level: Level::Active,
        follow: Follow::Pin,
        template: TemplateRef {
            id: "reviewer".to_string(),
            version: 1,
            hash: "h".to_string(),
        },
    }
}

fn grant(project: &str) -> Grant {
    Grant {
        bot: "reviewer".to_string(),
        project: project.to_string(),
        tools: Vec::new(),
        paths: Vec::new(),
        network: Vec::new(),
        commands: Vec::new(),
        card_id: "c1".to_string(),
        expires_at: FAR,
    }
}

fn one_off(id: &str, project: &str, recipe: &str, at: i64) -> Trigger {
    Trigger {
        id: id.to_string(),
        bot: "reviewer".to_string(),
        project: project.to_string(),
        kind: TriggerKind::OneOff { at },
        recipe: recipe.to_string(),
        active_hours: None,
        overlap: Overlap::Skip,
        catch_up: CatchUp::Merge,
        budget_share: 0,
        on: true,
        since: 0,
    }
}

fn hourly(id: &str, recipe: &str, since: i64) -> Trigger {
    Trigger {
        kind: TriggerKind::Cron {
            expr: "0 * * * *".to_string(),
            tz: "UTC".to_string(),
        },
        since,
        ..one_off(id, "p", recipe, 0)
    }
}

fn item(id: &str) -> WorkItem {
    WorkItem {
        id: id.to_string(),
        project: "p".to_string(),
        parent: None,
        kind: "bug".to_string(),
        title: "t".to_string(),
        state: State::Building,
        owner: None,
        priority: "normal".to_string(),
        dedupe_key: None,
        links: Vec::new(),
        created: 1,
        updated: 1,
        ..WorkItem::new("", "", "", "", 0)
    }
}

fn set_up(r: &Rig, triggers: &[Trigger]) {
    r.store.upsert_instance(&instance("p")).expect("instance");
    r.store.upsert_grant(&grant("p")).expect("grant");
    for t in triggers {
        r.store.add_trigger(t).expect("trigger");
    }
    r.switches.bots.set(true);
}

fn runs_of(r: &Rig, trigger: &str) -> Vec<Run> {
    r.store.runs_of_trigger(trigger, 50).expect("runs")
}

struct Sink;

impl crate::bots_digest::DigestSink for Sink {
    fn post(&self, _digest: &crate::bots_digest::Digest) -> bool {
        true
    }
}

#[test]
fn the_digest_starts_though_no_tool_has_a_reading() {
    let digest = crate::bots_digest::ReviewDigest::new(Arc::new(Sink));
    let r = rig(Recipes::new().with(Arc::new(digest)));
    set_up(
        &r,
        &[one_off(
            "t1",
            "p",
            notchling_work::bots::templates::DIGEST_RECIPE,
            HOUR,
        )],
    );
    let report = r.dispatcher.tick();
    assert_eq!(report.fired, 1);
    assert!(r.dispatcher.wait_idle(WAIT));
    assert_eq!(runs_of(&r, "t1").len(), 1);
    assert_eq!(r.told.unreadable(), 0);
}

#[test]
fn nothing_runs_while_the_switch_is_off() {
    let recipe = FakeRecipe::new("r", vec![]);
    let r = rig(Recipes::new().with(recipe.clone()));
    set_up(&r, &[one_off("t1", "p", "r", HOUR)]);
    r.switches.bots.set(false);
    let report = r.dispatcher.tick();
    assert!(!report.ran);
    assert!(r.dispatcher.wait_idle(WAIT));
    assert!(runs_of(&r, "t1").is_empty());
    assert!(recipe.runs().is_empty());
}

#[test]
fn a_due_trigger_fires_once() {
    let recipe = FakeRecipe::new("r", vec![]);
    let r = rig(Recipes::new().with(recipe.clone()));
    set_up(&r, &[one_off("t1", "p", "r", HOUR)]);
    let report = r.dispatcher.tick();
    assert_eq!(report.fired, 1);
    assert!(r.dispatcher.wait_idle(WAIT));
    let runs = runs_of(&r, "t1");
    assert_eq!(runs.len(), 1);
    assert_eq!(runs[0].outcome, Some(Outcome::Pass));
    assert_eq!(runs[0].idem_key, format!("trigger:t1:{HOUR}"));
    assert_eq!(r.dispatcher.tick().fired, 0);
    assert!(r.dispatcher.wait_idle(WAIT));
    assert_eq!(recipe.runs().len(), 1);
}

#[test]
fn the_same_idem_key_twice_is_one_run() {
    let recipe = FakeRecipe::new("r", vec![]);
    let r = rig(Recipes::new().with(recipe.clone()));
    set_up(&r, &[one_off("t1", "p", "r", HOUR)]);
    let earlier = Run {
        id: "earlier".to_string(),
        item: None,
        trigger: Some("t1".to_string()),
        machine: "local".to_string(),
        tool: "claude".to_string(),
        model: String::new(),
        idem_key: format!("trigger:t1:{HOUR}"),
        started: 1,
        ended: Some(2),
        outcome: Some(Outcome::Pass),
    };
    r.store.start_run(&earlier).expect("start");
    r.store.end_run("earlier", 2, Outcome::Pass).expect("end");
    let report = r.dispatcher.tick();
    assert_eq!(report.fired, 0);
    assert!(r.dispatcher.wait_idle(WAIT));
    assert!(recipe.runs().is_empty());
    assert_eq!(runs_of(&r, "t1").len(), 1);
    assert_eq!(r.store.last_fired("t1").expect("fired"), Some(HOUR));
}

#[test]
fn missed_fires_merge_into_one_run() {
    let recipe = FakeRecipe::new("r", vec![]);
    let r = rig(Recipes::new().with(recipe.clone()));
    r.clock.set(5 * HOUR + HOUR / 2);
    set_up(&r, &[hourly("t1", "r", 0)]);
    let report = r.dispatcher.tick();
    assert_eq!(report.fired, 1);
    assert_eq!(report.merged, 4);
    assert!(r.dispatcher.wait_idle(WAIT));
    assert_eq!(runs_of(&r, "t1").len(), 1);
    assert_eq!(recipe.runs().len(), 1);
    assert_eq!(r.dispatcher.tick().fired, 0);
}

#[test]
fn limits_over_the_line_skip_and_a_later_tick_fires() {
    let recipe = FakeRecipe::new("r", vec![]);
    let r = rig(Recipes::new().with(recipe.clone()));
    set_up(&r, &[one_off("t1", "p", "r", HOUR)]);
    let cases = [
        (
            Reading {
                usable: true,
                five_hour: Some(60.0),
                weekly: Some(10.0),
                weekly_resets_at: None,
                five_hour_resets_at: None,
            },
            Why::FiveHour,
        ),
        (
            Reading {
                usable: true,
                five_hour: Some(10.0),
                weekly: Some(70.0),
                weekly_resets_at: None,
                five_hour_resets_at: None,
            },
            Why::Weekly,
        ),
        (
            Reading {
                usable: false,
                five_hour: None,
                weekly: None,
                weekly_resets_at: None,
                five_hour_resets_at: None,
            },
            Why::Unusable,
        ),
    ];
    for (reading, why) in cases {
        r.limits.set("claude", reading);
        let report = r.dispatcher.tick();
        assert_eq!(report.fired, 0);
        assert_eq!(report.skipped(why), 1);
    }
    assert!(runs_of(&r, "t1").is_empty());
    r.limits.set(
        "claude",
        Reading {
            usable: true,
            five_hour: Some(59.0),
            weekly: Some(69.0),
            weekly_resets_at: None,
            five_hour_resets_at: None,
        },
    );
    assert_eq!(r.dispatcher.tick().fired, 1);
    assert!(r.dispatcher.wait_idle(WAIT));
    assert_eq!(recipe.runs().len(), 1);
}

#[test]
fn a_due_skip_is_returned_only_for_its_trigger() {
    use crate::bots_ops::BotsOps;
    use crate::consent_testkit::app_caller;
    use crate::op_group::OpGroup;
    use notchling_local_api::ops;
    use serde_json::json;

    let r = rig(Recipes::new().with(FakeRecipe::new("r", vec![])));
    set_up(
        &r,
        &[
            one_off("t1", "p", "r", HOUR),
            one_off("t2", "p", "r", 20 * HOUR),
        ],
    );
    let c = crate::setup_testkit::cards("trigger-last-skip");
    let clock = r.clock.clone();
    let group = BotsOps::new(
        r.store.clone(),
        c.consent.clone(),
        r.switches.bots.clone(),
        Arc::new(move || clock.now_ms()),
    );
    group.bind_dispatcher(&r.dispatcher);
    let triggers = || {
        group
            .call(
                &app_caller(),
                ops::BOTS_TRIGGERS,
                &json!({"bot": "reviewer", "project": "p"}),
            )
            .expect("triggers")
    };
    let before = triggers();
    assert!(before["triggers"][0].get("lastSkipMs").is_none());
    r.limits.set(
        "claude",
        Reading {
            five_hour: Some(61.0),
            ..Reading::room()
        },
    );
    assert_eq!(r.dispatcher.tick().skipped(Why::FiveHour), 1);
    let reply = triggers();
    let rows = reply["triggers"].as_array().expect("trigger rows");
    let skipped = rows
        .iter()
        .find(|row| row["id"] == "t1")
        .expect("due trigger");
    assert_eq!(skipped["lastSkipMs"], 10 * HOUR);
    assert_eq!(skipped["lastSkipWhy"], "five_hour");
    assert!(skipped.get("lastRun").is_none());
    let future = rows
        .iter()
        .find(|row| row["id"] == "t2")
        .expect("future trigger");
    assert!(future.get("lastSkipMs").is_none());
    assert!(future.get("lastSkipWhy").is_none());

    r.limits.set("claude", Reading::room());
    r.clock.set(11 * HOUR);
    assert_eq!(r.dispatcher.tick().fired, 1);
    assert!(r.dispatcher.wait_idle(WAIT));
    let reply = triggers();
    let skipped = reply["triggers"]
        .as_array()
        .expect("trigger rows")
        .iter()
        .find(|row| row["id"] == "t1")
        .expect("due trigger");
    assert_eq!(skipped["lastRun"]["startedMs"], 11 * HOUR);
    assert_eq!(skipped["lastSkipMs"], 10 * HOUR);
}

#[test]
fn an_overlap_records_the_skip_at_the_tick_time() {
    let recipe = FakeRecipe::new("r", vec![Script::UntilCancelled]);
    let r = rig(Recipes::new().with(recipe));
    let trigger = hourly("t1", "r", 9 * HOUR);
    set_up(&r, std::slice::from_ref(&trigger));
    assert_eq!(r.dispatcher.tick().fired, 1);
    let next_tick = 11 * HOUR + 1000;
    r.clock.set(next_tick);
    assert_eq!(r.dispatcher.tick().skipped(Why::Overlap), 1);
    assert_eq!(
        r.dispatcher
            .last_skip(&trigger)
            .map(|(at, why)| (at, why.name())),
        Some((next_tick, "overlap")),
    );
    r.switches.bots.set(false);
    assert!(r.dispatcher.wait_idle(WAIT));
}

#[test]
fn old_antigravity_numbers_make_the_dispatch_skip_with_a_notice() {
    use notchling_engine::delegate::options::Tool;
    use notchling_engine::delegate::quota::{self, Pool, Quota};
    let dir = tempfile::tempdir().unwrap();
    quota::save(
        dir.path(),
        "antigravity",
        &Quota {
            fetched: 100.0,
            signed_in: true,
            reached: None,
            pools: vec![Pool {
                name: "p".into(),
                windows: Vec::new(),
            }],
        },
    );
    let reading =
        crate::bots_real::file_reading(dir.path(), Tool::Agy, 100.0 + quota::MAX_AGE_SECS + 1.0)
            .expect("a reading");
    let recipe = FakeRecipe::new("r", vec![]);
    let r = rig(Recipes::new().with(recipe.clone()));
    set_up(&r, &[hourly("t1", "r", 0)]);
    r.limits.set("claude", reading);
    let report = r.dispatcher.tick();
    assert_eq!(report.fired, 0);
    assert_eq!(report.skipped(Why::Unusable), 1);
    assert_eq!(r.told.unreadable(), 1);
    assert!(recipe.runs().is_empty());
}

#[test]
fn a_missing_reading_fails_closed_with_one_notice_a_day() {
    let recipe = FakeRecipe::new("r", vec![]);
    let r = rig(Recipes::new().with(recipe.clone()));
    set_up(&r, &[hourly("t1", "r", 0), hourly("t2", "r", 0)]);
    r.limits.lose("claude");
    let report = r.dispatcher.tick();
    assert_eq!(report.fired, 0);
    assert_eq!(report.skipped(Why::NoReading), 2);
    assert_eq!(r.told.unreadable(), 1);
    r.dispatcher.tick();
    assert_eq!(r.told.unreadable(), 1);
    assert!(recipe.runs().is_empty());
    r.limits.set(
        "claude",
        Reading {
            usable: false,
            five_hour: None,
            weekly: None,
            weekly_resets_at: None,
            five_hour_resets_at: None,
        },
    );
    r.dispatcher.tick();
    assert_eq!(r.told.unreadable(), 1);
    r.clock.set(34 * HOUR);
    r.limits.lose("claude");
    r.dispatcher.tick();
    assert_eq!(r.told.unreadable(), 2);
    r.limits.set("claude", Reading::room());
    assert!(r.dispatcher.tick().fired >= 1);
    assert!(r.dispatcher.wait_idle(WAIT));
}

#[test]
fn a_missing_grant_and_open_cards_skip() {
    let recipe = FakeRecipe::new("r", vec![]);
    let r = rig(Recipes::new().with(recipe.clone()));
    set_up(&r, &[one_off("t1", "p", "r", HOUR)]);
    r.store
        .upsert_grant(&Grant {
            expires_at: 5,
            ..grant("p")
        })
        .expect("grant");
    assert_eq!(r.dispatcher.tick().skipped(Why::NoGrant), 1);
    r.store.upsert_grant(&grant("p")).expect("grant");
    r.cards.0.store(3, Ordering::SeqCst);
    assert_eq!(r.dispatcher.tick().skipped(Why::Cards), 1);
    r.cards.0.store(2, Ordering::SeqCst);
    assert_eq!(r.dispatcher.tick().fired, 1);
    assert!(r.dispatcher.wait_idle(WAIT));
}

#[test]
fn two_sessions_at_once_in_a_project() {
    let hold = |name: &str| FakeRecipe::new(name, vec![Script::UntilCancelled]);
    let recipes = Recipes::new()
        .with(hold("a"))
        .with(hold("b"))
        .with(hold("c"));
    let r = rig(recipes);
    set_up(
        &r,
        &[
            one_off("t1", "p", "a", HOUR),
            one_off("t2", "p", "b", HOUR),
            one_off("t3", "p", "c", HOUR),
        ],
    );
    let report = r.dispatcher.tick();
    assert_eq!(report.fired, 2);
    assert_eq!(report.skipped(Why::SessionsInProject), 1);
    assert_eq!(r.dispatcher.live_runs(), 2);
    r.dispatcher.stop_all();
    assert!(r.dispatcher.wait_idle(WAIT));
}

#[test]
fn a_held_lease_skips_the_trigger() {
    let recipe = FakeRecipe::on_item("r", "w1", vec![]);
    let r = rig(Recipes::new().with(recipe.clone()));
    set_up(&r, &[one_off("t1", "p", "r", HOUR)]);
    r.store.insert_item(&item("w1")).expect("item");
    r.store
        .acquire("w1", "someone", r.clock.now_ms(), 600_000)
        .expect("acquire");
    let report = r.dispatcher.tick();
    assert_eq!(report.skipped(Why::Lease), 1);
    assert!(recipe.runs().is_empty());
}

#[test]
fn an_unknown_recipe_fails_the_run_without_retry() {
    let r = rig(Recipes::new());
    set_up(&r, &[one_off("t1", "p", "ghost", HOUR)]);
    let report = r.dispatcher.tick();
    assert_eq!(report.failed, 1);
    let runs = runs_of(&r, "t1");
    assert_eq!(runs.len(), 1);
    assert_eq!(runs[0].outcome, Some(Outcome::Failed));
    let again = r.dispatcher.tick();
    assert_eq!(again.failed, 0);
    assert_eq!(runs_of(&r, "t1").len(), 1);
}

#[test]
fn a_limit_hit_parks_notices_once_and_resumes_once() {
    let first = FakeRecipe::on_item(
        "r1",
        "w1",
        vec![Script::Finish(RecipeOutcome::LimitHit {
            resets_at: 11 * HOUR,
        })],
    );
    let second = FakeRecipe::on_item(
        "r2",
        "w2",
        vec![Script::Finish(RecipeOutcome::LimitHit {
            resets_at: 11 * HOUR + 1_000,
        })],
    );
    let r = rig(Recipes::new().with(first.clone()).with(second.clone()));
    set_up(
        &r,
        &[
            one_off("t1", "p", "r1", HOUR),
            one_off("t2", "p", "r2", HOUR),
        ],
    );
    r.store.insert_item(&item("w1")).expect("item");
    r.store.insert_item(&item("w2")).expect("item");
    assert_eq!(r.dispatcher.tick().fired, 2);
    assert!(r.dispatcher.wait_idle(WAIT));
    assert_eq!(r.told.count(), 1);
    assert_eq!(r.dispatcher.holds(), 2);
    for id in ["w1", "w2"] {
        let state = r.store.get_item(id).expect("get").expect("item").state;
        assert_eq!(state, State::Parked(Resume::Building));
        assert!(r.store.lease(id).expect("lease").is_none());
    }
    assert_eq!(runs_of(&r, "t1")[0].outcome, Some(Outcome::Parked));

    r.clock.set(11 * HOUR + 2 * JITTER_LOW_MS - 1);
    let early = r.dispatcher.tick();
    assert_eq!(early.resumed, 0);
    assert_eq!(early.skipped(Why::Held), 0);

    r.clock.set(11 * HOUR + 2 * JITTER_LOW_MS + 1_000);
    let resume = r.dispatcher.tick();
    assert_eq!(resume.resumed, 2);
    assert!(r.dispatcher.wait_idle(WAIT));
    assert_eq!(r.dispatcher.holds(), 0);
    assert_eq!(first.runs().len(), 2);
    assert_eq!(second.runs().len(), 2);
    for id in ["w1", "w2"] {
        let state = r.store.get_item(id).expect("get").expect("item").state;
        assert_eq!(state, State::Building);
    }
    assert_eq!(r.dispatcher.tick().resumed, 0);
    assert!(r.dispatcher.wait_idle(WAIT));
    assert_eq!(first.runs().len(), 2);
    assert_eq!(r.told.count(), 1);
}

#[test]
fn a_wall_that_keeps_coming_back_gives_one_notice_a_day_and_one_run_name() {
    let recipe = FakeRecipe::on_item(
        "r1",
        "w1",
        vec![
            Script::Finish(RecipeOutcome::LimitHit {
                resets_at: 11 * HOUR,
            }),
            Script::Finish(RecipeOutcome::LimitHit {
                resets_at: 13 * HOUR + 7 * 60_000,
            }),
            Script::Finish(RecipeOutcome::LimitHit {
                resets_at: 15 * HOUR + 3 * 60_000,
            }),
        ],
    );
    let r = rig(Recipes::new().with(recipe.clone()));
    set_up(&r, &[one_off("t1", "p", "r1", HOUR)]);
    r.store.insert_item(&item("w1")).expect("item");
    assert_eq!(r.dispatcher.tick().fired, 1);
    assert!(r.dispatcher.wait_idle(WAIT));
    for at in [12 * HOUR, 14 * HOUR] {
        r.clock.set(at);
        assert_eq!(r.dispatcher.tick().resumed, 1);
        assert!(r.dispatcher.wait_idle(WAIT));
    }
    let ids = recipe.runs();
    assert_eq!(ids.len(), 3);
    assert_eq!(ids[1].len(), ids[2].len());
    assert_eq!(r.told.count(), 1);
}

#[test]
fn a_grant_that_ends_gives_a_notice_two_days_before_and_one_on_the_day() {
    let r = rig(Recipes::new());
    set_up(&r, &[]);
    let ends = 10 * HOUR + 3 * 24 * HOUR;
    let mut short = grant("p");
    short.expires_at = ends;
    r.store.upsert_grant(&short).expect("grant");
    r.dispatcher.tick();
    assert!(r.told.grants().is_empty());
    r.clock.set(ends - 2 * 24 * HOUR + 1);
    r.dispatcher.tick();
    r.dispatcher.tick();
    assert_eq!(
        r.told.grants(),
        vec![("reviewer".to_string(), "p".to_string(), false)]
    );
    r.clock.set(ends - HOUR);
    r.dispatcher.tick();
    r.dispatcher.tick();
    assert_eq!(
        r.told.grants(),
        vec![
            ("reviewer".to_string(), "p".to_string(), false),
            ("reviewer".to_string(), "p".to_string(), true)
        ]
    );
}

#[test]
fn a_parked_trigger_does_not_fire_again_until_the_reset() {
    let recipe = FakeRecipe::new(
        "r",
        vec![Script::Finish(RecipeOutcome::LimitHit {
            resets_at: 20 * HOUR,
        })],
    );
    let r = rig(Recipes::new().with(recipe.clone()));
    r.clock.set(10 * HOUR + 1);
    set_up(&r, &[hourly("t1", "r", 9 * HOUR)]);
    assert_eq!(r.dispatcher.tick().fired, 1);
    assert!(r.dispatcher.wait_idle(WAIT));
    r.clock.set(12 * HOUR + 1);
    let report = r.dispatcher.tick();
    assert_eq!(report.fired, 0);
    assert_eq!(report.skipped(Why::Held), 1);
    assert_eq!(recipe.runs().len(), 1);
}

#[test]
fn turning_the_switch_off_cancels_running_recipes() {
    let recipe = FakeRecipe::on_item("r", "w1", vec![Script::UntilCancelled]);
    let r = rig(Recipes::new().with(recipe.clone()));
    set_up(&r, &[one_off("t1", "p", "r", HOUR)]);
    r.store.insert_item(&item("w1")).expect("item");
    assert_eq!(r.dispatcher.tick().fired, 1);
    assert_eq!(r.dispatcher.live_runs(), 1);
    assert!(r.store.lease("w1").expect("lease").is_some());
    r.switches.bots.set(false);
    assert_eq!(r.dispatcher.live_runs(), 0);
    assert!(r.dispatcher.wait_idle(WAIT));
    let runs = runs_of(&r, "t1");
    assert_eq!(runs[0].outcome, Some(Outcome::Interrupted));
    assert!(r.store.lease("w1").expect("lease").is_none());
    let state = r.store.get_item("w1").expect("get").expect("item").state;
    assert_eq!(state, State::Building);
}

#[test]
fn reconcile_ends_orphan_runs_and_frees_expired_leases() {
    let r = rig(Recipes::new());
    r.store.insert_item(&item("w1")).expect("item");
    let orphan = Run {
        id: "orphan".to_string(),
        item: Some("w1".to_string()),
        trigger: None,
        machine: "local".to_string(),
        tool: "claude".to_string(),
        model: String::new(),
        idem_key: "k".to_string(),
        started: 1,
        ended: None,
        outcome: None,
    };
    r.store.start_run(&orphan).expect("start");
    r.store
        .acquire("w1", "orphan", r.clock.now_ms() - 2 * HOUR, 600_000)
        .expect("acquire");
    r.switches.bots.set(true);
    let got = r.store.get_run("orphan").expect("get").expect("run");
    assert_eq!(got.outcome, Some(Outcome::Interrupted));
    assert!(r.store.lease("w1").expect("lease").is_none());
    let events = r.store.events("w1").expect("events");
    assert!(events.iter().any(|e| e.kind == EventKind::LeaseExpired));
}

#[test]
fn a_running_run_keeps_its_lease_alive() {
    let recipe = FakeRecipe::on_item("r", "w1", vec![Script::UntilCancelled]);
    let r = rig(Recipes::new().with(recipe.clone()));
    set_up(&r, &[one_off("t1", "p", "r", HOUR)]);
    r.store.insert_item(&item("w1")).expect("item");
    assert_eq!(r.dispatcher.tick().fired, 1);
    let first = r.store.lease("w1").expect("lease").expect("held");
    r.clock.advance(61_000);
    r.dispatcher.tick();
    let later = r.store.lease("w1").expect("lease").expect("held");
    assert_eq!(later.heartbeat, first.heartbeat + 61_000);
    assert_eq!(later.expires, first.expires + 61_000);
    r.dispatcher.close();
}

struct PanicRecipe;

impl crate::bots_recipe::Recipe for PanicRecipe {
    fn name(&self) -> &str {
        "panic"
    }

    fn tool(&self) -> String {
        "claude".to_string()
    }

    fn run(
        &self,
        _ctx: crate::bots_recipe::RunCtx,
        _cancel: crate::bots_recipe::CancelToken,
    ) -> RecipeOutcome {
        panic!("secret-panic-payload")
    }
}

#[test]
fn a_panicking_run_saves_a_plain_reason_without_panic_text() {
    let r = rig(Recipes::new().with(Arc::new(PanicRecipe)));
    set_up(&r, &[one_off("t1", "p", "panic", HOUR)]);
    assert_eq!(r.dispatcher.tick().fired, 1);
    assert!(r.dispatcher.wait_idle(WAIT));
    let runs = r.store.runs_of_trigger("t1", 1).expect("runs");
    assert_eq!(runs.len(), 1);
    assert_eq!(runs[0].outcome, Some(Outcome::Failed));
    let note = r
        .store
        .run_note(&runs[0].id)
        .expect("run note")
        .expect("saved note");
    assert!(!note.is_empty());
    assert!(!note.contains("secret-panic-payload"), "{note}");
}

#[test]
fn show_reports_held_since_and_reason_until_a_run_fires() {
    use crate::bots_ops::BotsOps;
    use crate::consent_testkit::app_caller;
    use crate::op_group::OpGroup;
    use notchling_local_api::ops;
    use serde_json::json;

    let r = rig(Recipes::new().with(FakeRecipe::new(
        "r",
        vec![Script::Finish(RecipeOutcome::Pass)],
    )));
    set_up(&r, &[hourly("t1", "r", 9 * HOUR)]);
    let c = crate::setup_testkit::cards("show-held");
    let clock = r.clock.clone();
    let group = BotsOps::new(
        r.store.clone(),
        c.consent.clone(),
        r.switches.bots.clone(),
        Arc::new(move || clock.now_ms()),
    );
    group.bind_dispatcher(&r.dispatcher);
    let show = || {
        group
            .call(
                &app_caller(),
                ops::BOTS_GET,
                &json!({"bot": "reviewer", "project": "p"}),
            )
            .expect("show")
    };
    let before = show();
    assert!(before.get("heldSinceMs").is_none(), "{before}");
    assert!(before.get("heldReason").is_none(), "{before}");

    r.limits.set(
        "claude",
        Reading {
            five_hour: Some(61.0),
            ..Reading::room()
        },
    );
    assert_eq!(r.dispatcher.tick().skipped(Why::FiveHour), 1);
    let held = show();
    assert_eq!(held["heldSinceMs"], 10 * HOUR);
    let reason = held["heldReason"].as_str().expect("heldReason");
    assert!(
        reason.contains("5-hour") || reason.contains("60%"),
        "{reason}"
    );

    r.limits.set(
        "claude",
        Reading {
            weekly: Some(71.0),
            ..Reading::room()
        },
    );
    r.clock.set(11 * HOUR);
    assert_eq!(r.dispatcher.tick().skipped(Why::Weekly), 1);
    let held_again = show();
    assert_eq!(held_again["heldSinceMs"], 10 * HOUR);
    let reason_again = held_again["heldReason"].as_str().expect("heldReason");
    assert!(
        reason_again.contains("weekly") || reason_again.contains("70%"),
        "{reason_again}"
    );

    r.limits.set("claude", Reading::room());
    r.clock.set(12 * HOUR);
    assert_eq!(r.dispatcher.tick().fired, 1);
    assert!(r.dispatcher.wait_idle(WAIT));
    let after = show();
    assert!(after.get("heldSinceMs").is_none(), "{after}");
    assert!(after.get("heldReason").is_none(), "{after}");
}

#[test]
fn a_parked_run_shows_its_own_reason_until_it_resumes() {
    use crate::bots_dispatch::NowRefusal;
    use crate::bots_ops::BotsOps;
    use crate::consent_testkit::app_caller;
    use crate::op_group::OpGroup;
    use notchling_local_api::ops;
    use serde_json::json;

    let r = rig(Recipes::new().with(FakeRecipe::new(
        "r",
        vec![
            Script::Finish(RecipeOutcome::LimitHit {
                resets_at: 20 * HOUR,
            }),
            Script::Finish(RecipeOutcome::Pass),
        ],
    )));
    set_up(&r, &[hourly("t1", "r", 9 * HOUR)]);
    let c = crate::setup_testkit::cards("parked-reason");
    let clock = r.clock.clone();
    let group = BotsOps::new(
        r.store.clone(),
        c.consent.clone(),
        r.switches.bots.clone(),
        Arc::new(move || clock.now_ms()),
    );
    group.bind_dispatcher(&r.dispatcher);
    let show = || {
        group
            .call(
                &app_caller(),
                ops::BOTS_GET,
                &json!({"bot": "reviewer", "project": "p"}),
            )
            .expect("show")
    };

    assert_eq!(r.dispatcher.tick().fired, 1);
    assert!(r.dispatcher.wait_idle(WAIT));
    let parked = show();
    assert_eq!(parked["heldSinceMs"], 10 * HOUR);
    let reason = parked["heldReason"].as_str().expect("heldReason");
    assert!(reason.to_lowercase().contains("limit"), "{reason}");
    assert!(!reason.contains("previous hold"), "{reason}");

    assert_eq!(
        r.dispatcher.run_now("reviewer", "p", "r", None),
        Err(NowRefusal::Skipped(Why::Held))
    );
    let after_now = show();
    assert_eq!(after_now["heldReason"], parked["heldReason"]);

    r.clock.set(11 * HOUR);
    assert_eq!(r.dispatcher.tick().skipped(Why::Held), 1);
    let after_hourly = show();
    assert_eq!(after_hourly["heldSinceMs"], 10 * HOUR);
    let hourly_reason = after_hourly["heldReason"].as_str().expect("heldReason");
    assert!(
        hourly_reason.to_lowercase().contains("limit"),
        "{hourly_reason}"
    );
    assert!(!hourly_reason.contains("previous hold"), "{hourly_reason}");

    r.limits.set(
        "claude",
        Reading {
            five_hour: Some(61.0),
            ..Reading::room()
        },
    );
    r.clock.set(21 * HOUR);
    assert_eq!(r.dispatcher.tick().skipped(Why::FiveHour), 1);
    let blocked = show();
    let blocked_reason = blocked["heldReason"].as_str().expect("heldReason");
    assert!(
        blocked_reason.contains("5-hour") || blocked_reason.contains("60%"),
        "{blocked_reason}"
    );

    r.clock.set(22 * HOUR);
    assert_eq!(r.dispatcher.tick().skipped(Why::Held), 1);
    let still_blocked = show();
    assert_eq!(still_blocked["heldReason"], blocked["heldReason"]);

    r.limits.set("claude", Reading::room());
    r.clock.set(23 * HOUR);
    assert_eq!(r.dispatcher.tick().resumed, 1);
    assert!(r.dispatcher.wait_idle(WAIT));
    let cleared = show();
    assert!(cleared.get("heldSinceMs").is_none(), "{cleared}");
    assert!(cleared.get("heldReason").is_none(), "{cleared}");
}

#[test]
fn hold_is_hidden_while_switch_bot_or_trigger_is_off_or_paused() {
    use crate::bots_ops::BotsOps;
    use crate::consent_testkit::app_caller;
    use crate::op_group::OpGroup;
    use notchling_local_api::ops;
    use serde_json::json;

    let r = rig(Recipes::new().with(FakeRecipe::new(
        "r",
        vec![Script::Finish(RecipeOutcome::Pass)],
    )));
    set_up(&r, &[hourly("t1", "r", 9 * HOUR)]);
    let c = crate::setup_testkit::cards("hidden-hold");
    let clock = r.clock.clone();
    let group = BotsOps::new(
        r.store.clone(),
        c.consent.clone(),
        r.switches.bots.clone(),
        Arc::new(move || clock.now_ms()),
    );
    group.bind_dispatcher(&r.dispatcher);
    let show = || {
        group
            .call(
                &app_caller(),
                ops::BOTS_GET,
                &json!({"bot": "reviewer", "project": "p"}),
            )
            .expect("show")
    };

    r.limits.set(
        "claude",
        Reading {
            five_hour: Some(61.0),
            ..Reading::room()
        },
    );
    assert_eq!(r.dispatcher.tick().skipped(Why::FiveHour), 1);
    assert!(show().get("heldReason").is_some());

    r.switches.bots.set(false);
    assert!(show().get("heldReason").is_none(), "{}", show());
    assert!(show().get("heldSinceMs").is_none(), "{}", show());
    r.switches.bots.set(true);
    assert!(show().get("heldReason").is_some());

    r.store.set_paused(Some("p"), true).unwrap();
    assert!(show().get("heldReason").is_none(), "{}", show());
    r.store.set_paused(Some("p"), false).unwrap();
    assert!(show().get("heldReason").is_some());

    r.store.set_trigger_on("t1", false).unwrap();
    assert!(show().get("heldReason").is_none(), "{}", show());
    r.store.set_trigger_on("t1", true).unwrap();
    assert!(show().get("heldReason").is_some());

    let mut off = instance("p");
    off.level = Level::Off;
    r.store.upsert_instance(&off).unwrap();
    assert!(show().get("heldReason").is_none(), "{}", show());
    r.store.upsert_instance(&instance("p")).unwrap();
    assert!(show().get("heldReason").is_some());
}

#[test]
fn an_overlap_skip_is_not_recorded_as_a_hold() {
    use crate::bots_ops::BotsOps;
    use crate::consent_testkit::app_caller;
    use crate::op_group::OpGroup;
    use notchling_local_api::ops;
    use serde_json::json;

    let r = rig(Recipes::new().with(FakeRecipe::new("r", vec![Script::UntilCancelled])));
    set_up(&r, &[hourly("t1", "r", 9 * HOUR)]);
    let c = crate::setup_testkit::cards("overlap-no-hold");
    let clock = r.clock.clone();
    let group = BotsOps::new(
        r.store.clone(),
        c.consent.clone(),
        r.switches.bots.clone(),
        Arc::new(move || clock.now_ms()),
    );
    group.bind_dispatcher(&r.dispatcher);
    let show = || {
        group
            .call(
                &app_caller(),
                ops::BOTS_GET,
                &json!({"bot": "reviewer", "project": "p"}),
            )
            .expect("show")
    };

    assert_eq!(r.dispatcher.tick().fired, 1);
    assert_eq!(r.dispatcher.live_runs(), 1);
    r.clock.set(11 * HOUR);
    assert_eq!(r.dispatcher.tick().skipped(Why::Overlap), 1);

    let during = show();
    assert!(during.get("heldSinceMs").is_none(), "{during}");
    assert!(during.get("heldReason").is_none(), "{during}");

    r.dispatcher.stop_all();
    assert!(r.dispatcher.wait_idle(WAIT));
    let after = show();
    assert!(after.get("heldSinceMs").is_none(), "{after}");
    assert!(after.get("heldReason").is_none(), "{after}");

    let triggers = group
        .call(
            &app_caller(),
            ops::BOTS_TRIGGERS,
            &json!({"bot": "reviewer", "project": "p"}),
        )
        .expect("triggers");
    assert_eq!(triggers["triggers"][0]["lastSkipWhy"], "overlap");
}

#[path = "dispatch_order_tests.rs"]
mod order;

#[path = "dispatch_stop_tests.rs"]
mod stop;

#[path = "dispatch_orphan_tests.rs"]
mod orphan;

#[path = "dispatch_bind_tests.rs"]
mod bind;

#[path = "dispatch_sweep_tests.rs"]
mod sweep;

#[path = "dispatch_job_tests.rs"]
mod job;
