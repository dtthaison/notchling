use super::*;
use crate::bots_personal_ops::tests::{app, held, installed, root};
use crate::bots_personal_ops::turns::pins_tests::{asked, full_until, refused, wire};
use crate::op_group::OpGroup;
use notchling_local_api::ops;
use notchling_work::bots::personal::turns::FakeSpawner;
use serde_json::json;
use std::sync::Mutex;

fn caught(ops: &Arc<PersonalOps>) -> Arc<Mutex<Vec<BotNotice>>> {
    let seen: Arc<Mutex<Vec<BotNotice>>> = Arc::new(Mutex::new(Vec::new()));
    let keep = seen.clone();
    ops.bind_notify(Arc::new(move |n| keep.lock().expect("seen").push(n)));
    seen
}

#[test]
fn a_due_reminder_becomes_one_notice_and_a_day_with_a_routine_gets_one_digest() {
    let r = root();
    let (spawn, _) = held();
    let ops = installed(&r.0, spawn);
    let seen = caught(&ops);
    ops.call(
        &app(),
        ops::BOTS_REMINDER_ADD,
        &json!({"bot": "assistant", "text": "Call the bank", "at": 5_000}),
    )
    .expect("add");
    let first = ops.routine_pass(6_000);
    assert_eq!(first.reminders, 1);
    assert_eq!(first.fired, 0);
    assert!(!first.awake);
    assert_eq!(ops.routine_pass(7_000).reminders, 0);
    let (home, _) = personal::load(&ops.store, &ops.data, "Personal", "assistant").expect("load");
    routine_tick::finish(
        &ops.data,
        &home,
        Finished {
            routine: "morning-brief",
            fire_at: 6_000,
            started: 6_000,
            summary: "Rain at noon.",
            marks: Vec::new(),
        },
        8_000,
    )
    .expect("finish");
    assert_eq!(ops.routine_pass(DAY_MS + 7_000).digests, 1);
    assert_eq!(ops.routine_pass(DAY_MS + 70_000).digests, 0);
    let seen = seen.lock().expect("seen");
    assert_eq!(seen.len(), 2);
    assert_eq!(seen[0].detail, "Call the bank");
    assert!(seen[0].id.starts_with("bot-reminder:"));
    assert!(seen[1].id.starts_with("bot-digest:"));
    assert!(seen[1].detail.contains("1 routine ran"));
    assert!(seen[1].detail.contains("1 reminder"));
    assert!(!ops.awake_wanted(DAY_MS));
}

#[test]
fn a_brief_that_fails_its_checks_goes_back_to_the_brain_then_passes() {
    let r = root();
    let (spawn, _) = held();
    let ops = installed(&r.0, spawn);
    let fake = FakeSpawner::new(vec![
        vec![BrainEvent::Done],
        vec![
            BrainEvent::Text("- Rain at noon. https://example.com/w".into()),
            BrainEvent::Done,
        ],
    ]);
    let (home, _) = personal::load(&ops.store, &ops.data, "Personal", "assistant").expect("load");
    let routine = Routine {
        id: "morning-brief".into(),
        cron: "0 7 * * *".into(),
        tz: "UTC".into(),
        prompt: None,
        skills: vec!["morning-brief".into()],
        skip: Vec::new(),
        stale_after_ms: routines::DEFAULT_STALE_MS,
    };
    assert_eq!(prompt_of(&routine), "/morning-brief");
    let ran = run_routine(
        &fake,
        &home,
        (&routine, &CoreNotes::default()),
        "h",
        &[],
        None,
    );
    assert_eq!(ran.reply, "- Rain at noon. https://example.com/w");
    assert!(ran.issues.is_empty());
}

fn brief() -> Routine {
    Routine {
        id: "morning-brief".into(),
        cron: "0 7 * * *".into(),
        tz: "UTC".into(),
        prompt: None,
        skills: vec!["morning-brief".into()],
        skip: Vec::new(),
        stale_after_ms: routines::DEFAULT_STALE_MS,
    }
}

#[test]
fn a_link_the_run_did_not_read_sends_the_brief_back() {
    let r = root();
    let (spawn, _) = held();
    let ops = installed(&r.0, spawn);
    let (home, _) = personal::load(&ops.store, &ops.data, "Personal", "assistant").expect("load");
    let fake = FakeSpawner::new(vec![
        vec![
            BrainEvent::Accepted {
                session: Some("s1".into()),
            },
            BrainEvent::Text(
                "- Rain. https://example.com/w\n- Trains. https://example.com/t".into(),
            ),
            BrainEvent::Done,
        ],
        vec![
            BrainEvent::Accepted {
                session: Some("s2".into()),
            },
            BrainEvent::Text("- Rain. https://example.com/w".into()),
            BrainEvent::Done,
        ],
    ]);
    let asked: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
    let seen = asked.clone();
    let fetched: Fetched = Arc::new(move |_root: &Path, session: &str| {
        seen.lock().expect("asked").push(session.to_string());
        Some(vec!["https://example.com/w".to_string()])
    });
    let ran = run_routine(
        &fake,
        &home,
        (&brief(), &CoreNotes::default()),
        "h",
        &[],
        Some(&fetched),
    );
    assert_eq!(ran.reply, "- Rain. https://example.com/w");
    assert!(ran.issues.is_empty());
    assert_eq!(ran.read, vec!["https://example.com/w".to_string()]);
    assert_eq!(taint(!ran.read.is_empty()), vec![MARK_TAINTED.to_string()]);
    assert_eq!(*asked.lock().expect("asked"), vec!["s1", "s2"]);
    let sent = fake.sent();
    assert_eq!(sent.len(), 2);
    assert!(sent[1].0.contains("https://example.com/t"));
    let unknown = FakeSpawner::new(vec![vec![
        BrainEvent::Text("- Trains. https://example.com/t".into()),
        BrainEvent::Done,
    ]]);
    let ran = run_routine(
        &unknown,
        &home,
        (&brief(), &CoreNotes::default()),
        "h",
        &[],
        Some(&fetched),
    );
    assert!(ran.issues.is_empty());
    assert!(ran.unknown);
    assert_eq!(ran.marks(), vec![MARK_TAINTED.to_string()]);
    assert_eq!(unknown.sent().len(), 1);
    assert!(issue_line(&check_kit::CheckIssue::UnreadLink(
        "https://example.com/t".into()
    ))
    .contains("https://example.com/t"));
}

#[test]
fn what_a_routines_run_says_it_read_goes_on_its_episode() {
    use notchling_work::bots::personal::taint::RunMarks;
    let r = root();
    let (spawn, _) = held();
    let ops = installed(&r.0, spawn);
    let (home, _) = personal::load(&ops.store, &ops.data, "Personal", "assistant").expect("load");
    let fake = FakeSpawner::new(vec![
        vec![BrainEvent::Marks(RunMarks::GUARDED), BrainEvent::Done],
        vec![
            BrainEvent::Text("- Rain at noon. https://example.com/w".into()),
            BrainEvent::Done,
        ],
    ]);
    let ran = run_routine(
        &fake,
        &home,
        (&brief(), &CoreNotes::default()),
        "h",
        &[],
        None,
    );
    assert_eq!(fake.sent().len(), 2);
    assert_eq!(ran.marks(), RunMarks::GUARDED.marks());
    ops.settle(&home, &brief(), (2_000, 2_000, None), None, ran);
    let eps = notchling_work::bots::personal::episodes::Episodes::new(&home).list();
    assert_eq!(eps.len(), 1);
    assert_eq!(eps[0].marks, RunMarks::GUARDED.marks());
}

#[test]
fn a_routine_takes_its_brain_from_the_pool_like_a_chat_turn() {
    use notchling_work::bots::personal::brain::Choice;
    let r = root();
    let (spawn, _) = held();
    let ops = installed(&r.0, spawn);
    let (home, st) = personal::load(&ops.store, &ops.data, "Personal", "assistant").expect("load");
    let def = personal::definition(&home).expect("def");
    let (hash, none, _) = ops
        .routine_brain(&home, &st, &def, 2_000)
        .0
        .expect("no pool");
    assert!(!hash.is_empty());
    assert!(none.is_empty());
    let choice = |tool: &str| Choice {
        tool: tool.into(),
        account: "a".into(),
        model: "m".into(),
        effort: "high".into(),
        window: None,
    };
    ops.bind_pool(Arc::new(move |_role: &str, _now: i64| {
        Ok((vec![choice("claude"), choice("codex")], Vec::new()))
    }));
    let (_, picked, _) = ops.routine_brain(&home, &st, &def, 2_000).0.expect("pool");
    assert_eq!(picked.len(), 2);
    let fake = FakeSpawner::new(vec![vec![
        BrainEvent::Text("Half".into()),
        BrainEvent::Limit {
            reset_at: Some(9_000),
        },
    ]]);
    let ran = run_routine(
        &fake,
        &home,
        (&brief(), &CoreNotes::default()),
        &hash,
        &picked,
        None,
    );
    assert_eq!(ran.limit, Some(Some(9_000)));
}

#[test]
fn a_pool_that_cannot_be_read_stops_the_routine_before_a_brain_starts() {
    let r = root();
    let (spawn, _) = held();
    let ops = installed(&r.0, spawn);
    let (home, st) = personal::load(&ops.store, &ops.data, "Personal", "assistant").expect("load");
    let def = personal::definition(&home).expect("def");
    ops.bind_pool(Arc::new(|_role: &str, _now: i64| {
        Err("brain_timeout".to_string())
    }));
    assert!(ops.routine_brain(&home, &st, &def, 2_000).0.is_err());
}

#[test]
fn nothing_runs_while_bots_are_off() {
    let r = root();
    let (spawn, _) = held();
    let _ = installed(&r.0, spawn.clone());
    let ops = PersonalOps::new(
        r.0.clone(),
        Arc::new(notchling_work::bots::BotStore::open(&r.0).expect("store")),
        crate::switches::SwitchFlag::in_memory("bots", "Bots are off.", false),
        Arc::new(|| 1_000),
        spawn,
    );
    assert_eq!(ops.routine_pass(6_000), RoutinePass::default());
    assert!(!ops.awake_wanted(6_000));
}

fn fire_now(ops: &Arc<PersonalOps>) -> (BotHome, personal::BotState, Definition) {
    let (home, st) = personal::load(&ops.store, &ops.data, "Personal", "assistant").expect("load");
    let def = personal::definition(&home).expect("def");
    (home, st, def)
}

fn outcomes(ops: &Arc<PersonalOps>) -> Vec<String> {
    routines::read_log(&routines::log_path(
        &ops.data,
        &personal::canonical_org("Personal"),
        "assistant",
    ))
    .into_iter()
    .map(|f| f.outcome)
    .collect()
}

#[test]
fn a_routine_whose_brain_cannot_start_is_sent_back_for_a_retry_not_spent() {
    let r = root();
    let (spawn, jobs) = held();
    let ops = installed(&r.0, spawn);
    let seen = caught(&ops);
    ops.bind_pool(Arc::new(|_role: &str, _now: i64| {
        Err("brain_timeout".to_string())
    }));
    let (home, st, def) = fire_now(&ops);
    ops.start_routine(home, &st, &def, brief(), 2_000, 2_000);
    assert!(jobs.lock().expect("jobs").is_empty());
    assert_eq!(outcomes(&ops), vec![routines::OUTCOME_RETRY.to_string()]);
    let seen = seen.lock().expect("seen");
    assert_eq!(seen.len(), 1);
    assert!(seen[0]
        .detail
        .starts_with(t::bots::assistant_routine_retry()));
}

type Held = Vec<(String, Option<i64>)>;

fn fire_pinned(
    accounts: &[&str],
    answers: &[(&str, serde_json::Value)],
) -> (Vec<String>, Vec<BotNotice>, Held, Vec<String>) {
    let r = root();
    let (spawn, jobs) = held();
    let ops = installed(&r.0, spawn);
    let seen = caught(&ops);
    let calls = wire(&ops, &r.0, accounts, answers);
    let holds: Arc<Mutex<Held>> = Arc::default();
    let sink = holds.clone();
    ops.bind_holds(Arc::new(move |brain: &str, until: Option<i64>| {
        sink.lock().expect("holds").push((brain.to_string(), until));
    }));
    let (home, st, def) = fire_now(&ops);
    ops.start_routine(home, &st, &def, brief(), 2_000, 2_000);
    let fired: Vec<_> = jobs.lock().expect("jobs").drain(..).collect();
    fired.into_iter().for_each(|job| job());
    let seen = seen.lock().expect("seen").drain(..).collect();
    let holds = holds.lock().expect("holds").clone();
    (asked(&calls), seen, holds, outcomes(&ops))
}

#[test]
fn a_routine_whose_first_pin_is_refused_runs_on_the_next_one() {
    let line = "- Rain at noon. https://example.com/w";
    for reason in ["limit_reached", "switch_off", "signed_out"] {
        let answers = [
            ("home", refused(reason)),
            ("work", json!({"ok": true, "session": "s1", "reply": line})),
        ];
        let (asked, seen, holds, _) = fire_pinned(&["home", "work"], &answers);
        assert_eq!(asked, ["home", "work"], "{reason}");
        assert_eq!(seen.len(), 1, "{reason}");
        assert!(seen[0].detail.starts_with(line), "{}", seen[0].detail);
        assert!(holds.is_empty(), "{reason}: {holds:?}");
    }
}

#[test]
fn a_routine_every_pin_refuses_ends_as_the_limit_that_resets_first() {
    let answers = [
        ("home", refused("signed_out")),
        ("work", full_until(9_000.0)),
        ("spare", full_until(7_000.0)),
    ];
    let (asked, seen, holds, _) = fire_pinned(&["home", "work", "spare"], &answers);
    assert_eq!(asked, ["home", "work", "spare"]);
    assert_eq!(seen[0].detail, t::bots::assistant_routine_limit());
    assert_eq!(holds, [("claude:spare".to_string(), Some(7_000_000))]);
}

#[test]
fn a_routine_no_pin_can_run_tells_why_and_is_sent_back_for_a_retry() {
    let answers = [
        ("home", refused("signed_out")),
        ("work", refused("signed_out")),
        ("spare", refused("switch_off")),
    ];
    let (asked, seen, holds, outcomes) = fire_pinned(&["home", "work", "spare"], &answers);
    assert_eq!(asked, ["home", "work", "spare"]);
    let told: Vec<&str> = seen.iter().map(|n| n.detail.as_str()).collect();
    let want = [
        t::bots::assistant_routine_retry().to_string(),
        t::delegate::seat_signed_out("home"),
        t::delegate::seat_signed_out("work"),
        t::delegate::seat_unavailable("spare"),
    ];
    assert_eq!(told, [want.join("\n")]);
    assert!(holds.is_empty(), "{holds:?}");
    assert_eq!(outcomes, [routines::OUTCOME_RETRY]);
}

#[test]
fn a_limit_is_kept_when_the_next_pin_cannot_start() {
    let answers = [("home", full_until(7_000.0))];
    let (asked, seen, holds, outcomes) = fire_pinned(&["home", "work"], &answers);
    assert_eq!(asked, ["home", "work"]);
    let told: Vec<&str> = seen.iter().map(|n| n.detail.as_str()).collect();
    assert_eq!(told, [t::bots::assistant_routine_limit()]);
    assert_eq!(holds, [("claude:home".to_string(), Some(7_000_000))]);
    assert_eq!(outcomes, [routines::OUTCOME_RETRY]);
}

#[test]
fn a_routine_that_hits_a_limit_is_retried_and_writes_no_episode() {
    let r = root();
    let (spawn, jobs) = held();
    let ops = installed(&r.0, spawn);
    let seen = caught(&ops);
    ops.bind_spawner(Arc::new(FakeSpawner::new(vec![vec![
        BrainEvent::Text("Half a brief".into()),
        BrainEvent::Limit {
            reset_at: Some(9_000),
        },
    ]])));
    let (home, st, def) = fire_now(&ops);
    ops.start_routine(home.clone(), &st, &def, brief(), 2_000, 2_000);
    let job = jobs.lock().expect("jobs").pop().expect("job");
    job();
    assert_eq!(outcomes(&ops), vec![routines::OUTCOME_RETRY.to_string()]);
    assert!(
        notchling_work::bots::personal::episodes::Episodes::new(&home)
            .list()
            .is_empty()
    );
    let seen = seen.lock().expect("seen");
    assert_eq!(seen.len(), 1);
    assert!(!seen[0].detail.contains("Half a brief"));
}

#[test]
fn reminders_wait_while_nothing_can_show_them() {
    let r = root();
    let (spawn, _) = held();
    let ops = installed(&r.0, spawn);
    ops.call(
        &app(),
        ops::BOTS_REMINDER_ADD,
        &json!({"bot": "assistant", "text": "Call the bank", "at": 5_000}),
    )
    .expect("add");
    assert_eq!(ops.routine_pass(6_000).reminders, 0);
    let seen = caught(&ops);
    assert_eq!(ops.routine_pass(7_000).reminders, 1);
    assert_eq!(seen.lock().expect("seen")[0].detail, "Call the bank");
}

struct Stuck {
    stopped: Arc<(Mutex<bool>, std::sync::Condvar)>,
}

impl Spawner for Stuck {
    fn start(
        &self,
        _req: &TurnRequest<'_>,
    ) -> Result<Box<dyn notchling_work::bots::personal::turns::BrainRun>, String> {
        let (lock, cv) = &*self.stopped;
        let mut stopped = lock.lock().expect("lock");
        let until = std::time::Instant::now() + Duration::from_secs(5);
        while !*stopped && std::time::Instant::now() < until {
            stopped = cv
                .wait_timeout(stopped, Duration::from_millis(50))
                .expect("wait")
                .0;
        }
        Err("killed".into())
    }

    fn stop(&self, _home: &Path) -> bool {
        let (lock, cv) = &*self.stopped;
        *lock.lock().expect("lock") = true;
        cv.notify_all();
        true
    }
}

#[test]
fn the_deadline_stops_a_brain_that_never_answers() {
    let r = root();
    let (spawn, _) = held();
    let ops = installed(&r.0, spawn);
    let (home, _) = personal::load(&ops.store, &ops.data, "Personal", "assistant").expect("load");
    let stuck = Stuck {
        stopped: Arc::new((Mutex::new(false), std::sync::Condvar::new())),
    };
    let began = std::time::Instant::now();
    let ran = run_routine_within(
        &stuck,
        &home,
        (&brief(), &CoreNotes::default()),
        ("h", &[]),
        None,
        Duration::from_millis(100),
    );
    assert!(ran.timed_out);
    assert!(began.elapsed() < Duration::from_secs(4));
    assert!(*stuck.stopped.0.lock().expect("lock"));
}

struct Full;

impl notchling_work::bots::personal::turns::BrainRun for Full {
    fn next(&mut self) -> Option<BrainEvent> {
        None
    }

    fn refused(&self) -> Option<BrainEvent> {
        Some(BrainEvent::Limit { reset_at: None })
    }
}

struct FullThenStuck(Stuck);

impl Spawner for FullThenStuck {
    fn start(
        &self,
        req: &TurnRequest<'_>,
    ) -> Result<Box<dyn notchling_work::bots::personal::turns::BrainRun>, String> {
        match req.pick.map(|pick| pick.account.as_str()) {
            Some("home") => Ok(Box::new(Full)),
            _ => self.0.start(req),
        }
    }

    fn stop(&self, home: &Path) -> bool {
        self.0.stop(home)
    }
}

#[test]
fn a_run_the_deadline_stopped_is_not_sent_back_for_an_earlier_pins_limit() {
    let r = root();
    let (spawn, _) = held();
    let ops = installed(&r.0, spawn);
    let (home, _) = personal::load(&ops.store, &ops.data, "Personal", "assistant").expect("load");
    let spawner = FullThenStuck(Stuck {
        stopped: Arc::new((Mutex::new(false), std::sync::Condvar::new())),
    });
    let picks = ["home", "work"].map(|account| Choice {
        tool: "claude".into(),
        account: account.into(),
        model: "m".into(),
        effort: "high".into(),
        window: None,
    });
    let within = Duration::from_millis(100);
    let none = CoreNotes::default();
    let ran = run_routine_within(
        &spawner,
        &home,
        (&brief(), &none),
        ("h", &picks),
        None,
        within,
    );
    assert!(ran.timed_out);
    assert_eq!(ran.limit, None);
}

#[test]
fn a_timed_out_run_keeps_no_brief_and_an_unchecked_run_says_so_and_is_tainted() {
    let r = root();
    let (spawn, _) = held();
    let ops = installed(&r.0, spawn);
    let seen = caught(&ops);
    let (home, _) = personal::load(&ops.store, &ops.data, "Personal", "assistant").expect("load");
    ops.settle(
        &home,
        &brief(),
        (2_000, 2_000, None),
        None,
        Ran {
            reply: "Half a brief".into(),
            timed_out: true,
            ..Ran::default()
        },
    );
    let eps = notchling_work::bots::personal::episodes::Episodes::new(&home);
    assert!(eps.list().is_empty());
    ops.settle(
        &home,
        &brief(),
        (3_000, 3_000, None),
        None,
        Ran {
            reply: "- Rain. https://example.com/w".into(),
            unknown: true,
            ..Ran::default()
        },
    );
    let list = eps.list();
    assert_eq!(list.len(), 1);
    assert_eq!(list[0].marks, vec![MARK_TAINTED.to_string()]);
    let seen = seen.lock().expect("seen");
    assert_eq!(seen[0].detail, t::bots::assistant_routine_timed_out());
    assert!(!seen[0].detail.contains("Half a brief"));
    assert!(seen[1]
        .detail
        .ends_with(t::bots::assistant_routine_unchecked()));
}
