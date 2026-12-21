use super::*;
use crate::bots::machine::{Ask, Resume};
use crate::bots::{Task, TaskStatus};

fn trigger(id: &str, share: u32) -> Trigger {
    Trigger {
        id: id.to_string(),
        bot: "reviewer".to_string(),
        project: "p1".to_string(),
        kind: TriggerKind::Cron {
            expr: "0 9 * * 1-5".to_string(),
            tz: "UTC+7".to_string(),
        },
        recipe: "digest".to_string(),
        active_hours: Some(ActiveHours {
            start_hour: 8,
            end_hour: 18,
        }),
        overlap: Overlap::Skip,
        catch_up: CatchUp::Merge,
        budget_share: share,
        on: true,
        since: 10,
    }
}

fn item(id: &str, key: Option<&str>) -> WorkItem {
    WorkItem {
        id: id.to_string(),
        project: "p1".to_string(),
        parent: None,
        kind: "bug".to_string(),
        title: "Fix it".to_string(),
        state: State::Proposed,
        owner: None,
        priority: "normal".to_string(),
        dedupe_key: key.map(str::to_string),
        links: vec!["issue:12".to_string()],
        created: 100,
        updated: 100,
        ..WorkItem::new("", "", "", "", 0)
    }
}

fn run(id: &str, key: &str) -> Run {
    Run {
        id: id.to_string(),
        item: Some("w1".to_string()),
        trigger: Some("t1".to_string()),
        machine: "mac".to_string(),
        tool: "claude".to_string(),
        model: "sonnet".to_string(),
        idem_key: key.to_string(),
        started: 1_000,
        ended: None,
        outcome: None,
    }
}

#[test]
fn instances_round_trip_and_filter() {
    let s = BotStore::in_memory_for_tests();
    let mut a = Instance {
        bot: "reviewer".to_string(),
        project: "p1".to_string(),
        organization: "personal".to_string(),
        level: Level::ReviewOnly,
        follow: Follow::Follow,
        template: TemplateRef {
            id: "review-only".to_string(),
            version: 3,
            hash: "abc".to_string(),
        },
    };
    s.upsert_instance(&a).expect("insert");
    let mut b = a.clone();
    b.project = "p2".to_string();
    b.level = Level::Watch;
    s.upsert_instance(&b).expect("insert");
    assert_eq!(s.list_instances(None, None).expect("list").len(), 2);
    assert_eq!(
        s.list_instances(Some("p1"), None).expect("list"),
        vec![a.clone()]
    );
    assert_eq!(
        s.list_instances(None, Some(Level::Watch)).expect("list"),
        vec![b]
    );
    a.level = Level::Off;
    a.follow = Follow::Ejected;
    s.upsert_instance(&a).expect("update");
    assert_eq!(
        s.list_instances(Some("p1"), Some(Level::Off))
            .expect("list"),
        vec![a]
    );
}

#[test]
fn grants_expire() {
    let s = BotStore::in_memory_for_tests();
    let g = Grant {
        bot: "reviewer".to_string(),
        project: "p1".to_string(),
        tools: vec!["Read".to_string()],
        paths: vec!["src".to_string()],
        network: vec![],
        commands: vec!["cargo test".to_string()],
        card_id: "c1".to_string(),
        expires_at: 500,
    };
    s.upsert_grant(&g).expect("grant");
    assert_eq!(
        s.live_grants("reviewer", "p1", 499).expect("live"),
        vec![g.clone()]
    );
    assert!(s
        .live_grants("reviewer", "p1", 500)
        .expect("live")
        .is_empty());
    assert!(g.is_live(499));
    assert!(!g.is_live(500));
}

#[test]
fn triggers_round_trip_and_cap() {
    let s = BotStore::in_memory_for_tests();
    for i in 0..MAX_TRIGGERS {
        s.add_trigger(&trigger(&format!("t{i}"), 0)).expect("add");
    }
    assert_eq!(
        s.add_trigger(&trigger("extra", 0)),
        Err(StoreError::Trigger(TriggerError::TooMany))
    );
    let listed = s.list_triggers("reviewer", "p1").expect("list");
    assert_eq!(listed.len(), MAX_TRIGGERS);
    assert_eq!(listed[0], trigger("t0", 0));
    assert!(s.remove_trigger("t0").expect("remove"));
    assert!(!s.remove_trigger("t0").expect("remove"));
    s.add_trigger(&trigger("extra", 0)).expect("room again");
    let mut other = trigger("o1", 0);
    other.project = "p2".to_string();
    other.kind = TriggerKind::Event {
        name: "pr.head".to_string(),
    };
    other.active_hours = None;
    s.add_trigger(&other)
        .expect("other project has its own cap");
    assert_eq!(
        s.list_triggers("reviewer", "p2").expect("list"),
        vec![other]
    );
}

#[test]
fn triggers_refuse_invalid_and_over_shared() {
    let s = BotStore::in_memory_for_tests();
    let mut bad = trigger("bad", 0);
    bad.kind = TriggerKind::Cron {
        expr: "*/5 * * * *".to_string(),
        tz: "UTC".to_string(),
    };
    assert_eq!(
        s.add_trigger(&bad),
        Err(StoreError::Trigger(TriggerError::TooFrequent))
    );
    s.add_trigger(&trigger("a", 60)).expect("add");
    assert_eq!(
        s.add_trigger(&trigger("b", 41)),
        Err(StoreError::Trigger(TriggerError::Share))
    );
    s.add_trigger(&trigger("b", 40)).expect("add");
    assert!(s.add_trigger(&trigger("a", 0)).is_err(), "duplicate id");
}

#[test]
fn fired_marks_and_running_check() {
    let s = BotStore::in_memory_for_tests();
    s.add_trigger(&trigger("t1", 0)).expect("add");
    assert_eq!(s.last_fired("t1").expect("last"), None);
    s.mark_fired("t1", 777).expect("mark");
    assert_eq!(s.last_fired("t1").expect("last"), Some(777));
    assert!(!s.trigger_running("t1").expect("running"));
    s.start_run(&run("r1", "k1")).expect("start");
    assert!(s.trigger_running("t1").expect("running"));
    s.end_run("r1", 2_000, Outcome::Pass).expect("end");
    assert!(!s.trigger_running("t1").expect("running"));
    assert!(s.set_trigger_on("t1", false).expect("pause"));
    assert!(!s.list_triggers("reviewer", "p1").expect("list")[0].on);
}

#[test]
fn a_second_run_with_the_same_key_returns_the_first() {
    let s = BotStore::in_memory_for_tests();
    let first = s.start_run(&run("r1", "same")).expect("start");
    assert!(matches!(first, RunStart::Started(_)));
    let second = s.start_run(&run("r2", "same")).expect("start");
    assert!(matches!(second, RunStart::Existing(_)));
    assert_eq!(second.run().id, "r1");
    assert!(s.get_run("r2").expect("get").is_none());
    let third = s.start_run(&run("r3", "other")).expect("start");
    assert!(matches!(third, RunStart::Started(_)));
}

#[test]
fn ending_a_run_records_the_outcome_once() {
    let s = BotStore::in_memory_for_tests();
    s.start_run(&run("r1", "k")).expect("start");
    let ended = s.end_run("r1", 2_000, Outcome::Issues).expect("end");
    assert_eq!(ended.ended, Some(2_000));
    assert_eq!(ended.outcome, Some(Outcome::Issues));
    let again = s.end_run("r1", 3_000, Outcome::Pass).expect("end");
    assert_eq!(again.ended, Some(2_000));
    assert_eq!(again.outcome, Some(Outcome::Issues));
    assert_eq!(
        s.end_run("nope", 1, Outcome::Pass),
        Err(StoreError::Missing)
    );
    assert_eq!(s.runs_of_trigger("t1", 20).expect("runs").len(), 1);
}

#[test]
fn leases_block_others_until_they_expire() {
    let s = BotStore::in_memory_for_tests();
    let first = s.acquire("w1", "run-a", 1_000, 600).expect("acquire");
    assert_eq!(first.expires, 1_600);
    match s.acquire("w1", "run-b", 1_100, 600) {
        Err(LeaseError::Held(held)) => assert_eq!(held.holder, "run-a"),
        other => panic!("expected held, got {other:?}"),
    }
    let renewed = s.acquire("w1", "run-a", 1_200, 600).expect("same holder");
    assert_eq!(renewed.expires, 1_800);
    assert!(s.expired(1_799).expect("expired").is_empty());
    assert_eq!(s.expired(1_800).expect("expired").len(), 1);
    let taken = s
        .acquire("w1", "run-b", 1_800, 600)
        .expect("expired lease taken");
    assert_eq!(taken.holder, "run-b");
    assert!(s.expired(1_800).expect("expired").is_empty());
}

#[test]
fn heartbeat_extends_only_a_live_lease_of_the_holder() {
    let s = BotStore::in_memory_for_tests();
    s.acquire("w1", "run-a", 1_000, 600).expect("acquire");
    let beat = s.heartbeat("w1", "run-a", 1_300, 600).expect("beat");
    assert_eq!(beat.heartbeat, 1_300);
    assert_eq!(beat.expires, 1_900);
    assert!(matches!(
        s.heartbeat("w1", "run-b", 1_400, 600),
        Err(LeaseError::Held(_))
    ));
    assert_eq!(
        s.heartbeat("w1", "run-a", 1_900, 600),
        Err(LeaseError::Lost)
    );
    assert_eq!(s.heartbeat("nope", "run-a", 1, 1), Err(LeaseError::Lost));
    assert!(s.release("w1", "run-a").expect("release"));
    assert!(!s.release("w1", "run-a").expect("release"));
    assert!(s.lease("w1").expect("lease").is_none());
}

#[test]
fn a_second_item_with_the_same_key_returns_the_first() {
    let s = BotStore::in_memory_for_tests();
    let first = s.insert_item(&item("w1", Some("k"))).expect("insert");
    assert_eq!(
        first,
        ItemInsert {
            id: "w1".to_string(),
            fresh: true
        }
    );
    let second = s.insert_item(&item("w2", Some("k"))).expect("insert");
    assert_eq!(
        second,
        ItemInsert {
            id: "w1".to_string(),
            fresh: false
        }
    );
    assert!(s.get_item("w2").expect("get").is_none());
    let mut elsewhere = item("w3", Some("k"));
    elsewhere.project = "p2".to_string();
    assert!(s.insert_item(&elsewhere).expect("insert").fresh);
    assert!(s.insert_item(&item("w4", None)).expect("insert").fresh);
    assert!(s.insert_item(&item("w5", None)).expect("insert").fresh);
    assert_eq!(s.get_item("w1").expect("get"), Some(item("w1", Some("k"))));
}

#[test]
fn state_changes_only_through_the_machine() {
    let s = BotStore::in_memory_for_tests();
    s.insert_item(&item("w1", None)).expect("insert");
    assert_eq!(
        s.apply("w1", Event::Started, 200, None),
        Err(StoreError::Refused(Refusal {
            from: State::Proposed,
            event: "started"
        }))
    );
    assert_eq!(
        s.get_item("w1").expect("get").expect("item").state,
        State::Proposed
    );
    assert_eq!(
        s.apply("w1", Event::QueuedLabel, 210, None),
        Ok(State::Queued)
    );
    assert_eq!(
        s.apply("w1", Event::Started, 220, Some("r1")),
        Ok(State::Planning)
    );
    assert_eq!(
        s.apply("w1", Event::PlanReady, 230, None),
        Ok(State::WaitingForYou(Ask::Plan))
    );
    assert_eq!(
        s.apply("w1", Event::PlanApproved, 240, None),
        Ok(State::Building)
    );
    assert_eq!(
        s.apply("w1", Event::LimitHit { resets_at: 9_000 }, 250, None),
        Ok(State::Parked(Resume::Building))
    );
    assert_eq!(
        s.apply("w1", Event::LimitReset, 260, None),
        Ok(State::Building)
    );
    assert_eq!(
        s.apply("w1", Event::FixFailed { attempt: 3 }, 270, None),
        Ok(State::Stuck)
    );
    assert_eq!(
        s.apply("nope", Event::Closed, 1, None),
        Err(StoreError::Missing)
    );
    let stored = s.get_item("w1").expect("get").expect("item");
    assert_eq!(stored.state, State::Stuck);
    assert_eq!(stored.updated, 270);
    let log = s.events("w1").expect("events");
    assert_eq!(log.len(), 8);
    assert_eq!(log[0].kind, EventKind::Created);
    assert_eq!(log[2].run.as_deref(), Some("r1"));
    assert_eq!(log[5].count, Some(9_000));
    assert_eq!(log[7].to, Some(State::Stuck));
}

#[test]
fn an_event_keeps_who_which_device_and_which_card_apart() {
    let s = BotStore::in_memory_for_tests();
    let mut waiting = item("w1", None);
    waiting.state = State::WaitingForYou(Ask::Plan);
    s.insert_item(&waiting).expect("insert");
    let actor = Actor::by("phone")
        .card(Some("c-1"))
        .device(Some("Pixel 7;x/y"));
    s.apply_by("w1", Event::PlanApproved, 300, None, &actor)
        .expect("apply");
    let log = s.events("w1").expect("events");
    let last = log.last().expect("event");
    assert_eq!(last.by, "phone");
    assert_eq!(last.device.as_deref(), Some("Pixel7xy"));
    assert_eq!(last.card.as_deref(), Some("c-1"));
    assert_eq!(log[0].device, None);
    let blank = Actor::by("mac").device(Some(" ;/ "));
    assert_eq!(blank.device, None);
    let long = Actor::by("mac").device(Some(&"d".repeat(80)));
    assert_eq!(long.device.map(|d| d.len()), Some(32));
}

#[test]
fn tasks_keep_their_order_and_status() {
    let s = BotStore::in_memory_for_tests();
    for (i, id) in ["b", "a"].iter().enumerate() {
        s.add_task(&Task {
            item: "w1".to_string(),
            id: id.to_string(),
            title: format!("task {id}"),
            status: TaskStatus::Todo,
            order: i as u32,
        })
        .expect("add");
    }
    assert!(s.set_task_status("w1", "a", TaskStatus::Done).expect("set"));
    assert!(!s
        .set_task_status("w1", "zz", TaskStatus::Done)
        .expect("set"));
    let tasks = s.list_tasks("w1").expect("list");
    assert_eq!(tasks[0].id, "b");
    assert_eq!(tasks[1].status, TaskStatus::Done);
}

#[test]
fn run_events_land_in_the_item_log() {
    let s = BotStore::in_memory_for_tests();
    s.insert_item(&item("w1", None)).expect("insert");
    s.start_run(&run("r1", "k")).expect("start");
    s.end_run("r1", 2_000, Outcome::Pass).expect("end");
    s.acquire("w1", "r1", 1_000, 10).expect("lease");
    let kinds: Vec<EventKind> = s
        .events("w1")
        .expect("events")
        .iter()
        .map(|e| e.kind)
        .collect();
    assert_eq!(
        kinds,
        vec![
            EventKind::Created,
            EventKind::RunStarted,
            EventKind::RunEnded,
            EventKind::LeaseAcquired
        ]
    );
}

#[test]
fn migrates_a_schema_11_database() {
    let db = Connection::open_in_memory().expect("db");
    store::testkit::migrate(&db).expect("migrate");
    db.execute_batch(
        "DROP TABLE bot_instances; DROP TABLE bot_grants; DROP TABLE bot_triggers;
         DROP TABLE bot_runs; DROP TABLE work_items; DROP TABLE work_tasks;
         DROP TABLE work_leases; DROP TABLE work_events; PRAGMA user_version = 11;",
    )
    .expect("downgrade");
    db.execute(
        "INSERT INTO settings (key, value) VALUES ('keep', 'me')",
        [],
    )
    .expect("setting");
    store::testkit::migrate(&db).expect("upgrade");
    let version: i64 = db
        .pragma_query_value(None, "user_version", |r| r.get(0))
        .expect("version");
    assert_eq!(version, notchling_engine::store::testkit::SCHEMA);
    let kept: String = db
        .query_row("SELECT value FROM settings WHERE key = 'keep'", [], |r| {
            r.get(0)
        })
        .expect("kept");
    assert_eq!(kept, "me");
    let s = BotStore { db: Mutex::new(db) };
    s.insert_item(&item("w1", None))
        .expect("insert after upgrade");
    s.add_trigger(&trigger("t1", 0))
        .expect("trigger after upgrade");
}

#[test]
fn open_runs_lists_only_runs_without_an_end() {
    let s = BotStore::in_memory_for_tests();
    s.start_run(&run("r1", "k1")).expect("start");
    s.start_run(&run("r2", "k2")).expect("start");
    s.end_run("r1", 2_000, Outcome::Failed).expect("end");
    let open = s.open_runs().expect("open");
    assert_eq!(open.len(), 1);
    assert_eq!(open[0].id, "r2");
    assert_eq!(
        s.get_run("r1").expect("get").expect("run").outcome,
        Some(Outcome::Failed)
    );
}

#[test]
fn migrating_from_schema_14_adds_the_priority_table_and_keeps_the_rest() {
    let db = Connection::open_in_memory().expect("db");
    store::testkit::migrate(&db).expect("migrate");
    db.execute_batch("DROP TABLE bot_priority; PRAGMA user_version = 14;")
        .expect("downgrade");
    db.execute(
        "INSERT INTO settings (key, value) VALUES ('keep', 'me')",
        [],
    )
    .expect("setting");
    store::testkit::migrate(&db).expect("upgrade");
    let version: i64 = db
        .pragma_query_value(None, "user_version", |r| r.get(0))
        .expect("version");
    assert_eq!(version, notchling_engine::store::testkit::SCHEMA);
    let found: i64 = db
        .query_row(
            "SELECT COUNT(*) FROM sqlite_master WHERE type = 'table' AND name = 'bot_priority'",
            [],
            |r| r.get(0),
        )
        .expect("count");
    assert_eq!(found, 1);
    let kept: String = db
        .query_row("SELECT value FROM settings WHERE key = 'keep'", [], |r| {
            r.get(0)
        })
        .expect("kept");
    assert_eq!(kept, "me");
}

#[test]
fn migrating_from_schema_13_adds_the_review_tables_and_keeps_the_rest() {
    let db = Connection::open_in_memory().expect("db");
    store::testkit::migrate(&db).expect("migrate");
    db.execute_batch(
        "DROP TABLE bot_projects; DROP TABLE bot_poll; DROP TABLE bot_reviews;
         DROP TABLE bot_review_feedback; DROP TABLE bot_outputs; PRAGMA user_version = 13;",
    )
    .expect("downgrade");
    db.execute(
        "INSERT INTO settings (key, value) VALUES ('keep', 'me')",
        [],
    )
    .expect("setting");
    store::testkit::migrate(&db).expect("upgrade");
    let version: i64 = db
        .pragma_query_value(None, "user_version", |r| r.get(0))
        .expect("version");
    assert_eq!(version, notchling_engine::store::testkit::SCHEMA);
    for table in [
        "bot_projects",
        "bot_poll",
        "bot_reviews",
        "bot_review_feedback",
        "bot_outputs",
    ] {
        let found: i64 = db
            .query_row(
                "SELECT COUNT(*) FROM sqlite_master WHERE type = 'table' AND name = ?1",
                [table],
                |r| r.get(0),
            )
            .expect("count");
        assert_eq!(found, 1, "{table}");
    }
    let s = BotStore { db: Mutex::new(db) };
    s.set_project_repo(&crate::bots::review_state::ProjectRepo {
        project: "p".to_string(),
        repo: "octo/hello".to_string(),
        root: "/work/p".to_string(),
        trusted: Vec::new(),
    })
    .expect("repo after upgrade");
    assert!(s.project_repo("p").expect("read").is_some());
}

#[test]
fn a_step_updates_the_detail_and_records_it_without_leaving_the_state() {
    use super::machine::Detail;
    let s = BotStore::in_memory_for_tests();
    let mut work = item("w1", None);
    work.state = State::Building;
    s.insert_item(&work).expect("insert");
    assert_eq!(
        s.apply("w1", Event::Step(Detail::Checking), 270, Some("r1")),
        Ok(State::Building)
    );
    let saved = s.get_item("w1").expect("get").expect("item");
    assert_eq!(saved.detail.as_deref(), Some("checking"));
    assert_eq!(saved.state, State::Building);
    assert_eq!(saved.since, work.since);
    assert_eq!(saved.rev, work.rev + 1);
    assert!(s
        .apply("w1", Event::Step(Detail::Reviewing), 280, None)
        .is_err());
    let events = s.events("w1").expect("events");
    assert_eq!(events.len(), 2);
    assert_eq!(events[1].kind, EventKind::Step(Detail::Checking));
    assert_eq!(events[1].from, Some(State::Building));
    assert_eq!(events[1].to, Some(State::Building));
    assert_eq!(events[1].run.as_deref(), Some("r1"));
}

#[test]
fn a_park_notice_is_claimed_once_across_a_restart() {
    use notchling_engine::sessions::testutil::TempDir;
    let tmp = TempDir::new("park-notice");
    let root = tmp.path("data");
    {
        let s = BotStore::open(&root).expect("store");
        let mut work = item("w1", None);
        work.state = State::Building;
        s.insert_item(&work).expect("insert");
        assert!(!s.claim_park_notice("w1", 250).expect("active"));
        s.apply("w1", Event::Park, 260, None).expect("park");
        assert!(s.claim_park_notice("w1", 270).expect("first notice"));
    }
    let s = BotStore::open(&root).expect("restart");
    assert!(!s.claim_park_notice("w1", 280).expect("already noticed"));
    s.apply("w1", Event::LimitReset, 290, None).expect("resume");
    s.apply("w1", Event::Park, 300, None).expect("park again");
    assert!(s.claim_park_notice("w1", 310).expect("next notice"));
}
