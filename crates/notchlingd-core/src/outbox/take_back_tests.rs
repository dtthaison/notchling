use super::dispatch::{agy_holding, wait_for_load};
use super::*;
use crate::consent_testkit::verified;
use crate::outbox_ops::Owner;
use crate::outbox_testkit::rig;
use notchling_local_api::bind_identity;

const STARTED: &str = "It has already started on this message. Press Stop instead.";
const ME: &str = "5b6c7d8e-1f2a-4b3c-8d4e-9f0a1b2c3d4e";
const OTHERS: [&str; 3] = ["codex:t1", "agy:c9", "antigravity:c9"];

fn taken(b: &Bench, id: &str) -> Value {
    b.outbox.take_back_latest(id).unwrap()
}

fn refused<T: std::fmt::Debug>(done: Result<T, notchling_local_api::ApiError>) -> String {
    done.unwrap_err().message
}

#[test]
fn codex_queued_behind_a_turn_is_taken_back_and_the_rest_keep_their_order() {
    let c = codex("back-order");
    c.running_turn();
    c.s.spawner.push(FakeRun::ok(&[TURN_STARTED, DONE]));
    let one = c.b.send(&c.id, "one");
    let two = c.b.send(&c.id, "two");
    let three = c.b.send(&c.id, "three");
    let four = c.b.send(&c.id, "four");
    let mut p = c.b.postmen.postman(&one.session);
    p.pass(c.b.at(T0));
    assert_eq!(taken(&c.b, &c.id), json!({"taken": true}));
    assert_eq!(c.b.row(&four.id), None, "the newest goes first");
    c.b.outbox
        .call(&app(), ops::OUTBOX_REMOVE, &json!({"id": two.id}))
        .unwrap();
    c.finish_turn();
    p.pass(c.b.at(T0 + 1_000));
    let specs = c.s.spawner.specs();
    assert_eq!(specs.len(), 2);
    let sent = specs[1].args.last().map(String::as_str);
    assert_eq!(sent, Some("one\n\nthree"));
    assert_eq!(c.b.row(&three.id), None);
    c.s.idle();
}

#[test]
fn an_agy_message_taken_back_while_queued_never_goes_out() {
    let (a, _) = agy_holding(None, std::time::Duration::from_millis(100));
    let row = a.b.send(ROW, "hi");
    assert_eq!(taken(&a.b, ROW), json!({"taken": true}));
    assert_eq!(a.b.row(&row.id), None);
    a.b.postmen.postman(&row.session).pass(a.b.at(T0));
    assert!(a.rig.spawner.spawned().is_empty());
}

#[test]
fn the_postman_leaves_a_codex_row_a_take_back_owns() {
    let c = codex("back-claim");
    c.s.spawner.push(FakeRun::ok(&[TURN_STARTED, DONE]));
    let row = c.b.send(&c.id, "hi");
    let mut p = c.b.postmen.postman(&row.session);
    let claim = c.b.outbox.claim(&row.id, Owner::TakeBack).expect("free");
    p.pass(c.b.at(T0));
    assert!(c.s.spawner.specs().is_empty(), "not while it is claimed");
    assert_eq!(c.b.state(&row.id), Some((State::Queued, None)));
    drop(claim);
    p.pass(c.b.at(T0 + 1_000));
    assert_eq!(c.s.spawner.specs().len(), 1);
    c.s.idle();
}

#[test]
fn the_postman_leaves_an_agy_row_a_take_back_owns() {
    let (a, _) = agy_holding(None, std::time::Duration::from_millis(100));
    let row = a.b.send(ROW, "hi");
    let mut p = a.b.postmen.postman(&row.session);
    let claim = a.b.outbox.claim(&row.id, Owner::TakeBack).expect("free");
    p.pass(a.b.at(T0));
    assert_eq!(a.b.state(&row.id), Some((State::Queued, None)));
    assert!(a.rig.spawner.spawned().is_empty());
    drop(claim);
}

enum Way {
    TakeBack,
    Remove,
    Edit,
    Hold,
    Unsay,
}

const WAYS: [Way; 5] = [Way::TakeBack, Way::Remove, Way::Edit, Way::Hold, Way::Unsay];

fn try_way(b: &Bench, way: &Way, row: &Row) -> Result<Value, notchling_local_api::ApiError> {
    let call = |op, args| b.outbox.call(&app(), op, &args);
    match way {
        Way::TakeBack => b.outbox.take_back_latest(&row.session),
        Way::Remove => call(ops::OUTBOX_REMOVE, json!({"id": row.id})),
        Way::Edit => call(ops::OUTBOX_EDIT, json!({"id": row.id, "text": "changed"})),
        Way::Hold => call(ops::OUTBOX_HOLD, json!({"id": row.id, "on": true})),
        Way::Unsay => b.outbox.unsay_row(row),
    }
}

#[test]
fn an_agy_message_still_loading_comes_back_every_way() {
    for way in WAYS {
        let (a, load) = agy_holding(None, std::time::Duration::from_secs(20));
        let row = a.b.send_with(ROW, "hi", Some(json!({"by": ME})));
        let mut p = a.b.postmen.postman(&row.session);
        let at = a.b.at(T0);
        let passing = std::thread::spawn(move || {
            p.pass(at);
            p
        });
        let request = wait_for_load(&load);
        assert_eq!(a.b.state(&row.id), Some((State::Sending, None)));
        let done = try_way(&a.b, &way, &row);
        let mut p = passing.join().unwrap();
        let answer = done.unwrap();
        let process = a.rig.process();
        assert!(process.requests("session/prompt").is_empty());
        process.push(&json!({"jsonrpc": "2.0", "id": request["id"], "result": {}}));
        p.pass(a.b.at(T0 + 5_000));
        let prompts = process.requests("session/prompt");
        match way {
            Way::TakeBack => assert_eq!(answer, json!({"taken": true})),
            Way::Remove => assert_eq!(answer, json!({"removed": true})),
            Way::Unsay => assert_eq!(answer, json!({"unsaid": true})),
            Way::Edit => assert_eq!(answer, json!({"edited": true})),
            Way::Hold => assert_eq!(answer, json!({"held": true})),
        }
        match way {
            Way::TakeBack | Way::Remove | Way::Unsay => {
                assert_eq!(a.b.row(&row.id), None);
                assert!(prompts.is_empty(), "nothing goes out");
            }
            Way::Edit => {
                assert_eq!(prompts.len(), 1, "run once");
                assert_eq!(prompts[0]["params"]["prompt"][0]["text"], "changed");
            }
            Way::Hold => {
                assert!(prompts.is_empty(), "held");
                assert!(a.b.row(&row.id).is_some());
            }
        }
    }
}

#[test]
fn once_agy_has_the_prompt_every_way_back_says_it_started() {
    for way in WAYS {
        let a = agy();
        a.rig.loaded();
        let row = a.b.send_with(ROW, "hi", Some(json!({"by": ME})));
        let taken = a.b.outbox.store().take(&row.id, T0).unwrap().unwrap();
        assert_eq!(a.courier.deliver(&taken, false).0, TryEnd::Ok);
        assert_eq!(a.b.state(&row.id), Some((State::Sending, None)));
        assert_eq!(refused(try_way(&a.b, &way, &taken)), STARTED);
        assert_eq!(a.b.row(&row.id).map(|r| r.text), Some("hi".to_string()));
    }
}

#[test]
fn a_message_on_its_way_is_being_sent_whatever_the_tool() {
    let r = rig();
    for id in ["codex:t1", "agy:c9", "job-idle"] {
        for way in WAYS {
            let row = r.send(id, "now");
            r.ops.store().take(&row.id, T0).unwrap().unwrap();
            let call = |op, args| r.ops.call(&app(), op, &args);
            let done = match way {
                Way::TakeBack => r
                    .acting
                    .call(&app(), ops::SESSION_TAKE_BACK, &json!({"id": id})),
                Way::Remove => call(ops::OUTBOX_REMOVE, json!({"id": row.id})),
                Way::Edit => call(ops::OUTBOX_EDIT, json!({"id": row.id, "text": "no"})),
                Way::Hold => call(ops::OUTBOX_HOLD, json!({"id": row.id, "on": true})),
                Way::Unsay => r.ops.unsay_row(&row),
            };
            assert_eq!(refused(done), "It's being sent.", "{id}");
            r.ops.store().delete(&row.id).unwrap();
        }
    }
}

#[test]
fn a_message_waits_while_antigravitys_own_process_works() {
    let (a, load) = agy_holding(None, std::time::Duration::from_secs(20));
    let first = a.b.send(ROW, "one");
    let mut p = a.b.postmen.postman(&first.session);
    let at = a.b.at(T0);
    let passing = std::thread::spawn(move || {
        p.pass(at);
        p
    });
    let request = wait_for_load(&load);
    let process = a.rig.process();
    process.push(&json!({"jsonrpc": "2.0", "id": request["id"], "result": {}}));
    let mut p = passing.join().unwrap();
    assert_eq!(a.b.row(&first.id), None, "the turn started");
    let second = a.b.send(ROW, "two");
    p.pass(a.b.at(T0 + 1_000));
    assert_eq!(
        a.b.state(&second.id),
        Some((State::Waiting, Some(Why::Turn)))
    );
    assert_eq!(process.requests("session/prompt").len(), 1);
    assert_eq!(taken(&a.b, ROW), json!({"taken": true}));
    assert_eq!(a.b.row(&second.id), None);
}

#[test]
fn a_take_back_racing_the_turn_start_takes_or_runs_the_message_never_both() {
    let c = codex("back-race");
    for n in 0..25 {
        c.s.spawner.push(FakeRun::ok(&[TURN_STARTED, DONE]));
        let before = c.s.spawner.specs().len();
        let row = c.b.send(&c.id, "hi");
        let mut p = c.b.postmen.postman(&row.session);
        let at = c.b.at(T0 + n * 10_000);
        let passing = std::thread::spawn(move || p.pass(at));
        let back = c.b.outbox.take_back_latest(&c.id);
        passing.join().unwrap();
        c.s.idle();
        let ran = c.s.spawner.specs().len() > before;
        let kept = c.b.row(&row.id).is_some();
        assert!(!(ran && back.is_ok()), "taken back and run, round {n}");
        assert!(ran || back.is_ok() || kept, "lost, round {n}: {back:?}");
        assert!(!(kept && (ran || back.is_ok())), "left over, round {n}");
        if kept {
            c.b.outbox.store().delete(&row.id).unwrap();
        }
    }
}

#[test]
fn a_queued_message_is_still_taken_back_after_a_restart() {
    let c = codex("back-restart");
    let row = c.b.send(&c.id, "kept");
    let roots = Roots {
        main_dir: std::env::temp_dir()
            .join("nl-take-back-none")
            .join("claude"),
        lanes_file: std::env::temp_dir()
            .join("nl-take-back-none")
            .join("lanes.json"),
    };
    let restarted = Arc::new(OutboxOps::new(
        c.b.outbox.store().clone(),
        Arc::new(Mutex::new(json!([]))),
        roots,
        c.s.acting.clone(),
        c.s.room.clone(),
        None,
    ));
    restarted.load(T0);
    assert_eq!(
        restarted.take_back_latest(&c.id).unwrap(),
        json!({"taken": true})
    );
    assert_eq!(c.b.row(&row.id), None);
    c.b.postmen.postman(&row.session).pass(c.b.at(T0));
    assert!(c.s.spawner.specs().is_empty());
}

#[test]
fn session_take_back_takes_the_held_message_of_every_tool() {
    let r = rig();
    for id in OTHERS {
        let row = r.send(id, "later");
        let done = r
            .acting
            .call(&app(), ops::SESSION_TAKE_BACK, &json!({"id": id}))
            .unwrap();
        assert_eq!(done, json!({"taken": true}), "{id}");
        assert_eq!(r.row(&row.id), None, "{id}");
    }
    let row = r.send("job-idle", "later");
    let done = r
        .acting
        .call(&app(), ops::SESSION_TAKE_BACK, &json!({"id": "job-idle"}))
        .unwrap();
    assert_eq!(done, json!({"taken": true}), "Claude Code");
    assert_eq!(r.row(&row.id), None);
}

#[test]
fn a_session_takes_back_its_own_message_to_codex_and_antigravity() {
    let r = rig();
    for id in ["codex:t1", "agy:c9", "job-idle"] {
        let said = r
            .ops
            .send(&SendArgs {
                id: id.into(),
                text: "by me".into(),
                clear_box: false,
                options: Some(json!({"by": ME})),
                via: Via::Agent,
            })
            .unwrap();
        let _who = bind_identity(Some(verified(ME)));
        let done = r
            .ops
            .call(
                &app(),
                ops::SESSION_UNSAY,
                &json!({"id": id, "outbox": said.id}),
            )
            .unwrap();
        assert_eq!(done, json!({"unsaid": true}), "{id}");
        assert_eq!(r.row(&said.id), None, "{id}");
    }
}
