use super::*;
use crate::bots_personal_ops::tests::{app, held, installed, root};
use crate::op_group::OpGroup;
use notchling_engine::bots::personal::turns::FakeSpawner;
use notchling_local_api::ops;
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
    let (reply, issues) = run_routine(&fake, &home, &routine, "h");
    assert_eq!(reply, "- Rain at noon. https://example.com/w");
    assert!(issues.is_empty());
}

#[test]
fn nothing_runs_while_bots_are_off() {
    let r = root();
    let (spawn, _) = held();
    let _ = installed(&r.0, spawn.clone());
    let ops = PersonalOps::new(
        r.0.clone(),
        Arc::new(notchling_engine::bots::BotStore::open(&r.0).expect("store")),
        crate::switches::SwitchFlag::in_memory("bots", "Bots are off.", false),
        Arc::new(|| 1_000),
        spawn,
    );
    assert_eq!(ops.routine_pass(6_000), RoutinePass::default());
    assert!(!ops.awake_wanted(6_000));
}
