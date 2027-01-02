use std::collections::BTreeSet;
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicI64, Ordering};
use std::sync::{Arc, Mutex};

use notchling_engine::inbox::{ActionId, State};
use notchling_local_api::ops;
use notchling_work::bots::personal::brain::{Choice, Hold};
use notchling_work::bots::personal::routines::{self, Fired, HOUR_MS, MINUTE_MS};
use notchling_work::bots::personal::{self as personal};
use notchling_work::bots::trigger::civil_to_ms;
use notchling_work::bots::BotStore;
use serde_json::json;

use super::BotNotice;
use crate::acting_ops_tests::FakeRoom;
use crate::bots_first_asks::FirstAsks;
use crate::bots_personal_ops::tests::{app, root};
use crate::bots_personal_ops::turns::pins_tests::{answered, full_until, refused, wire};
use crate::bots_personal_ops::PersonalOps;
use crate::bots_personal_wire::{close_open, notice_item};
use crate::inbox_ops::InboxOps;
use crate::limits_ops_tests::TempDir;
use crate::op_group::OpGroup;
use crate::switches::SwitchFlag;

const HOURLY: &str = "0 * * * *";
const DAILY: &str = "0 0 * * *";

type Told = Arc<Mutex<Vec<BotNotice>>>;

fn start() -> i64 {
    civil_to_ms(2026, 12, 1, 0, 0, 0)
}

fn after(minutes: i64) -> i64 {
    start() + minutes * MINUTE_MS
}

fn secs_after(minutes: i64) -> f64 {
    after(minutes) as f64 / 1000.0
}

struct World {
    ops: Arc<PersonalOps>,
    now: Arc<AtomicI64>,
    told: Told,
}

impl World {
    fn boot(dir: &Path) -> World {
        let now = Arc::new(AtomicI64::new(after(-1)));
        let clock = now.clone();
        let ops = PersonalOps::new(
            dir.to_path_buf(),
            Arc::new(BotStore::open(dir).expect("store")),
            SwitchFlag::in_memory("bots", "Bots are off.", true),
            Arc::new(move || clock.load(Ordering::SeqCst)),
            Arc::new(|job| job()),
        );
        let told: Told = Arc::default();
        let keep = told.clone();
        ops.bind_notify(Arc::new(move |n| keep.lock().expect("told").push(n)));
        World { ops, now, told }
    }

    fn scheduled(dir: &Path, cron: &str) -> World {
        let world = World::boot(dir);
        let ops = &world.ops;
        ops.call(&app(), ops::BOTS_PERSONAL_INSTALL, &json!({}))
            .expect("install");
        let (home, mut st) =
            personal::load(&ops.store, &ops.data, "Personal", "assistant").expect("load");
        let toml = home.file("bot.toml");
        let mut text = std::fs::read_to_string(&toml).expect("read");
        text.push_str(&format!(
            "\n[[triggers]]\nid = \"due\"\ncron = \"{cron}\"\ntz = \"UTC\"\n"
        ));
        std::fs::write(&toml, text).expect("write");
        st.installed_hash = home.definition_hash().expect("hash");
        personal::state::save(&ops.store, &home, &st).expect("pin");
        routines::set_on(
            &routines::on_path(&ops.data, home.organization(), home.bot()),
            "due",
            true,
        )
        .expect("on");
        world
    }

    fn minutes(&self, range: std::ops::RangeInclusive<i64>) {
        for minute in range {
            self.now.store(after(minute), Ordering::SeqCst);
            self.ops.routine_pass(after(minute));
        }
    }

    fn rows(&self, outcome: &str) -> Vec<(i64, i64)> {
        let minute = |at: i64| (at - start()) / MINUTE_MS;
        let path = routines::log_path(
            &self.ops.data,
            &personal::canonical_org("Personal"),
            "assistant",
        );
        routines::read_log(&path)
            .into_iter()
            .filter(|f: &Fired| f.outcome == outcome)
            .map(|f| (minute(f.fire_at), minute(f.at)))
            .collect()
    }

    fn tries(&self) -> Vec<i64> {
        self.rows(routines::OUTCOME_RETRY)
            .into_iter()
            .map(|(_, at)| at)
            .collect()
    }

    fn notices(&self) -> Vec<BotNotice> {
        let told = self.told.lock().expect("told");
        told.iter()
            .filter(|n| n.id.starts_with("routine-"))
            .cloned()
            .collect()
    }

    fn unreadable_pool(&self) {
        self.ops
            .bind_pool(Arc::new(|_: &str, _: i64| Err("brain_timeout".to_string())));
    }

    fn held_pool(&self, accounts: &[&str], held: &[(&str, i64)]) {
        let picks: Vec<Choice> = accounts
            .iter()
            .map(|a| Choice {
                tool: "claude".into(),
                account: a.to_string(),
                model: "m".into(),
                effort: "high".into(),
                window: None,
            })
            .collect();
        let holds: Vec<Hold> = held
            .iter()
            .map(|(a, minute)| Hold {
                tool: "claude".into(),
                account: a.to_string(),
                model: None,
                until: after(*minute),
            })
            .collect();
        self.ops.bind_pool(Arc::new(move |_: &str, _: i64| {
            Ok((picks.clone(), holds.clone()))
        }));
    }
}

#[test]
fn an_hourly_routine_that_cannot_start_for_a_day_tells_once_for_each_hour() {
    let r = root();
    let world = World::scheduled(&r.0, HOURLY);
    world.unreadable_pool();
    world.minutes(0..=24 * 60 - 1);
    let notices = world.notices();
    assert_eq!(notices.len(), 24);
    let ids: BTreeSet<&str> = notices.iter().map(|n| n.id.as_str()).collect();
    assert_eq!(ids.len(), 24);
    let tries = world.tries();
    assert_eq!(tries.len(), 24 * 7);
    assert_eq!(tries[..7], [0, 1, 3, 7, 15, 30, 45]);
}

#[test]
fn a_new_due_time_starts_again_at_a_minute_and_the_old_one_is_dropped() {
    let r = root();
    let world = World::scheduled(&r.0, HOURLY);
    world.unreadable_pool();
    world.minutes(0..=67);
    assert_eq!(
        world.rows(routines::OUTCOME_RETRY),
        [
            (0, 0),
            (0, 1),
            (0, 3),
            (0, 7),
            (0, 15),
            (0, 30),
            (0, 45),
            (60, 60),
            (60, 61),
            (60, 63),
            (60, 67),
        ]
    );
    assert_eq!(world.notices().len(), 2);
}

#[test]
fn a_limit_with_a_later_reset_is_not_tried_again_before_it() {
    let r = root();
    let world = World::scheduled(&r.0, DAILY);
    wire(
        &world.ops,
        &r.0,
        &["home"],
        &[("home", full_until(secs_after(40)))],
    );
    world.minutes(0..=84);
    assert_eq!(world.tries(), [0, 40, 42, 46, 54, 69, 84]);
    assert_eq!(world.notices().len(), 1);
}

#[test]
fn accounts_all_held_wait_for_the_first_reset_and_then_the_routine_runs() {
    let r = root();
    let world = World::scheduled(&r.0, DAILY);
    world.held_pool(&["home", "work"], &[("home", 50), ("work", 70)]);
    wire(&world.ops, &r.0, &["home"], &[("home", answered("s1"))]);
    world.minutes(0..=55);
    assert_eq!(world.tries(), [0]);
    assert_eq!(world.rows(routines::OUTCOME_ENDED), [(0, 50)]);
    let notices = world.notices();
    assert_eq!(notices.len(), 2);
    assert_eq!(notices[0].id, notices[1].id);
    assert!(
        notices[1].detail.starts_with("Hi."),
        "{}",
        notices[1].detail
    );
}

#[test]
fn an_account_that_was_held_and_resets_sooner_shortens_the_wait() {
    let r = root();
    let world = World::scheduled(&r.0, DAILY);
    world.held_pool(&["home", "work"], &[("home", 10)]);
    wire(
        &world.ops,
        &r.0,
        &["home"],
        &[
            ("home", answered("s1")),
            ("work", full_until(secs_after(300))),
        ],
    );
    world.minutes(0..=20);
    assert_eq!(world.tries(), [0]);
    assert_eq!(world.rows(routines::OUTCOME_ENDED), [(0, 10)]);
}

#[test]
fn after_a_restart_the_same_due_time_is_not_told_again() {
    let r = root();
    let before = World::scheduled(&r.0, DAILY);
    before.unreadable_pool();
    before.minutes(0..=0);
    assert_eq!(before.notices().len(), 1);
    drop(before);
    let again = World::boot(&r.0);
    again.unreadable_pool();
    again.minutes(1..=3);
    assert_eq!(again.tries(), [0, 1, 3]);
    assert_eq!(again.notices(), []);
}

#[test]
fn a_run_closes_the_notices_of_the_times_that_could_not_start() {
    let r = root();
    let world = World::scheduled(&r.0, HOURLY);
    let closed: Arc<Mutex<Vec<String>>> = Arc::default();
    let keep = closed.clone();
    world.ops.bind_close(Arc::new(move |id: &str| {
        keep.lock().expect("closed").push(id.to_string())
    }));
    let open = Arc::new(AtomicBool::new(false));
    let now_open = open.clone();
    world.ops.bind_pool(Arc::new(move |_: &str, _: i64| {
        if !now_open.load(Ordering::SeqCst) {
            return Err("brain_timeout".to_string());
        }
        let pick = Choice {
            tool: "claude".into(),
            account: "home".into(),
            model: "m".into(),
            effort: "high".into(),
            window: None,
        };
        Ok((vec![pick], Vec::new()))
    }));
    wire(&world.ops, &r.0, &["home"], &[("home", answered("s1"))]);
    world.minutes(0..=119);
    assert!(closed.lock().expect("closed").is_empty());
    open.store(true, Ordering::SeqCst);
    world.minutes(120..=120);
    let want = [
        format!("routine-due-{}", start()),
        format!("routine-due-{}", start() + HOUR_MS),
    ];
    assert_eq!(*closed.lock().expect("closed"), want);
    closed.lock().expect("closed").clear();
    world.minutes(180..=180);
    assert_eq!(world.rows(routines::OUTCOME_ENDED).len(), 2);
    assert!(closed.lock().expect("closed").is_empty());
}

#[test]
fn a_try_that_takes_a_moment_does_not_stretch_the_wait() {
    let r = root();
    let world = World::scheduled(&r.0, DAILY);
    let clock = world.now.clone();
    let pick = Choice {
        tool: "claude".into(),
        account: "home".into(),
        model: "m".into(),
        effort: "high".into(),
        window: None,
    };
    world.ops.bind_pool(Arc::new(move |_: &str, _: i64| {
        clock.fetch_add(5_000, Ordering::SeqCst);
        Ok((vec![pick.clone()], Vec::new()))
    }));
    wire(
        &world.ops,
        &r.0,
        &["home"],
        &[("home", refused("signed_out"))],
    );
    world.minutes(0..=15);
    assert_eq!(world.tries(), [0, 1, 3, 7, 15]);
}

#[test]
fn closing_takes_only_an_open_notice_out_of_the_inbox() {
    let tmp = TempDir::new("routine-close");
    let inbox = InboxOps::new(tmp.path("inbox"), Arc::new(FakeRoom::default()));
    for id in ["routine-due-1", "routine-due-2"] {
        let notice = BotNotice {
            id: id.into(),
            title: "t".into(),
            detail: "d".into(),
            at: after(0),
        };
        inbox.raise(notice_item(&notice), None);
    }
    inbox.resolve("routine-due-2", State::Answered, Some(ActionId::Done), None);
    for id in ["routine-due-1", "routine-due-2", "routine-due-3"] {
        close_open(&inbox, id);
    }
    assert!(inbox.own_item("routine-due-1").is_none());
    assert!(inbox.own_item("routine-due-2").is_some());
}

#[test]
fn a_routine_waits_for_each_of_its_times_apart() {
    let r = root();
    let world = World::scheduled(&r.0, HOURLY);
    let waited: Arc<Mutex<Vec<bool>>> = Arc::default();
    let (asks, seen) = (FirstAsks::default(), waited.clone());
    world.ops.bind_pool(Arc::new(move |_: &str, _: i64| {
        let waits = asks.of("r", 1.0).is_some();
        seen.lock().expect("seen").push(waits);
        asks.waits("r", 1.0);
        Err("brain_timeout".to_string())
    }));
    world.minutes(0..=60);
    let waited = waited.lock().expect("waited");
    assert_eq!(*waited, [false, true, true, true, true, true, true, false]);
}
