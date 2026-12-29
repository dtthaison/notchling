use super::*;
use crate::outbox_courier::NOTHING;
use notchling_engine::outbox::{after, After};
use notchling_engine::tools::acp::fake::{FakeSpawner, Responder};
use notchling_engine::tools::agy::elsewhere::Holder;
use std::sync::atomic::AtomicUsize;
use std::time::{Duration, Instant};

type Load = Arc<Mutex<Option<Value>>>;

fn holding(load: Load, fail: Option<&'static str>) -> FakeSpawner {
    let responder: Responder = Arc::new(move |m, p| match m["method"].as_str() {
        Some("initialize") => {
            p.push(&json!({"jsonrpc": "2.0", "id": m["id"], "result": {"protocolVersion": 1}}))
        }
        Some("session/load") => match fail {
            Some(why) => p.push(&json!({"jsonrpc": "2.0", "id": m["id"],
                                        "error": {"code": -1, "message": why}})),
            None => *load.lock().unwrap() = Some(m.clone()),
        },
        _ => {}
    });
    FakeSpawner::with_responder(responder)
}

pub(super) fn wait_for_load(load: &Load) -> Value {
    let end = Instant::now() + Duration::from_secs(10);
    loop {
        if let Some(request) = load.lock().unwrap().clone() {
            return request;
        }
        assert!(Instant::now() < end, "session/load never came");
        std::thread::sleep(Duration::from_millis(5));
    }
}

pub(super) fn agy_on(rig: agy_t::Rig) -> AgyBench {
    let b = bench(
        Arc::new(Acting::in_memory(true)),
        rig.room.clone(),
        None,
        Some(&rig.ops),
    );
    let courier = AgyCourier::new(rig.ops.clone());
    AgyBench { rig, b, courier }
}

pub(super) fn agy_holding(fail: Option<&'static str>, wait: Duration) -> (AgyBench, Load) {
    let load: Load = Arc::new(Mutex::new(None));
    let rig = agy_t::rig_full(true, holding(load.clone(), fail), Some("/fake/agy"), wait);
    (agy_on(rig), load)
}

fn sending(b: &Bench, id: &str) -> Row {
    let row = b.row(id).expect("the row is kept");
    assert_eq!(row.state, State::Sending);
    row
}

#[test]
fn agy_load_failure_keeps_the_row() {
    let (a, _) = agy_holding(Some("no such conversation"), Duration::from_secs(10));
    let row = a.b.send(ROW, "hi");
    a.b.postmen.postman(&row.session).pass(a.b.at(T0));
    assert_eq!(a.b.state(&row.id), Some((State::Waiting, Some(Why::Retry))));
    let note = a.b.outbox.note(&row.id).unwrap();
    assert!(note.contains("no such conversation"), "{note}");
    assert!(a.b.removed().is_empty());
}

#[test]
fn agy_prompt_dispatched_only_then_sent() {
    let (a, load) = agy_holding(None, Duration::from_secs(10));
    let row = a.b.send(ROW, "hi");
    let mut p = a.b.postmen.postman(&row.session);
    let at = a.b.at(T0);
    let passing = std::thread::spawn(move || p.pass(at));
    let request = wait_for_load(&load);
    std::thread::sleep(Duration::from_millis(100));
    sending(&a.b, &row.id);
    assert!(a.b.removed().is_empty(), "not Sent while the load runs");
    let process = a.rig.process();
    assert!(process.requests("session/prompt").is_empty());
    process.push(&json!({"jsonrpc": "2.0", "id": request["id"], "result": {}}));
    passing.join().unwrap();
    assert_eq!(a.b.row(&row.id), None);
    assert_eq!(a.b.removed()[0]["why"], "sent");
    assert_eq!(process.requests("session/prompt").len(), 1);
}

#[test]
fn agy_timed_out_dispatch_is_retried_and_never_goes_out() {
    let (a, load) = agy_holding(None, Duration::from_millis(100));
    let row = a.b.send(ROW, "hi");
    a.b.postmen.postman(&row.session).pass(a.b.at(T0));
    assert_eq!(a.b.state(&row.id), Some((State::Waiting, Some(Why::Retry))));
    let note = a.b.outbox.note(&row.id).unwrap();
    assert!(note.contains("took too long to load"), "{note}");
    assert!(a.b.removed().is_empty());
    let request = wait_for_load(&load);
    let process = a.rig.process();
    process.push(&json!({"jsonrpc": "2.0", "id": request["id"], "result": {}}));
    std::thread::sleep(Duration::from_millis(200));
    assert!(process.requests("session/prompt").is_empty());
}

fn stopped_while_loading(a: &AgyBench, load: &Load) -> (Row, Row) {
    let row = a.b.send(ROW, "hi");
    let mut p = a.b.postmen.postman(&row.session);
    let at = a.b.at(T0);
    let passing = std::thread::spawn(move || p.pass(at));
    let request = wait_for_load(load);
    let end = Instant::now() + Duration::from_secs(10);
    while !a.rig.ops.is_busy(ROW.trim_start_matches("agy:")) {
        assert!(Instant::now() < end, "never on its way");
        std::thread::sleep(Duration::from_millis(5));
    }
    let behind = a.b.send(ROW, "next");
    a.rig.call(CANCEL, json!({"id": ROW})).unwrap();
    while a.b.state(&behind.id).map(|(state, _)| state) != Some(State::Sending) {
        assert!(Instant::now() < end, "still held: {:?}", a.b.row(&row.id));
        std::thread::sleep(Duration::from_millis(5));
    }
    let process = a.rig.process();
    process.push(&json!({"jsonrpc": "2.0", "id": request["id"], "result": {}}));
    passing.join().unwrap();
    let prompts = process.requests("session/prompt");
    assert_eq!(prompts.len(), 1, "only the one behind goes out");
    assert_eq!(prompts[0]["params"]["prompt"][0]["text"], "next");
    assert_eq!(a.b.row(&behind.id), None);
    (row, behind)
}

#[test]
fn agy_message_taken_back_by_stop_stays_as_not_sent_and_lets_the_next_one_go() {
    for followed in [true, false] {
        let (a, load) = agy_holding(None, Duration::from_secs(10));
        a.rig.room.app.store(followed, Ordering::SeqCst);
        if followed {
            let topic = notchling_local_api::topics::OUTBOX.to_owned();
            a.rig.room.following.lock().unwrap().push(topic);
        }
        let (row, behind) = stopped_while_loading(&a, &load);
        let kept = a.b.row(&row.id).expect("its text is not lost");
        let why = Some(Why::TakenBack);
        assert_eq!((kept.state, kept.why), (State::Unsure, why), "{followed}");
        assert!(kept.aside_ms.is_some(), "it holds nothing");
        let removed = a.b.removed();
        assert_eq!(removed.len(), 1, "only the one behind left: {removed:?}");
        assert_eq!(removed[0]["id"], json!(behind.id));
        assert_eq!(removed[0]["why"], "sent");
        let mut p = a.b.postmen.postman(&row.session);
        for minutes in 1..10 {
            p.pass(a.b.at(T0 + minutes * 60_000));
        }
        let sent = a.rig.process().requests("session/prompt").len();
        assert_eq!(sent, 1, "never sent by itself");
        let call = |op: &str, args| a.b.outbox.call(&app(), op, &args);
        let listed = call("outbox.list", json!({})).unwrap();
        assert_eq!(listed[0]["why"], "taken_back");
        assert_eq!(listed[0].get("attemptMs"), None, "it never went in");
        let marked = call("outbox.remove", json!({"id": row.id, "sent": true}));
        assert!(marked.is_err(), "it was not sent");
        call("outbox.resend", json!({"id": row.id})).unwrap();
        assert_eq!(a.b.state(&row.id), Some((State::Queued, None)));
    }
}

#[test]
fn agy_acting_off_before_dispatch_waits() {
    let (a, load) = agy_holding(None, Duration::from_secs(10));
    let row = a.b.send(ROW, "hi");
    let taken = a.b.outbox.store().take(&row.id, T0).unwrap().unwrap();
    let courier = AgyCourier::new(a.rig.ops.clone());
    let delivering = std::thread::spawn(move || courier.deliver(&taken, false));
    wait_for_load(&load);
    a.rig.acting.set(false);
    a.rig.ops.acting_off();
    let (end, tried, note) = delivering.join().unwrap();
    assert_eq!((end, tried, note), (TryEnd::NotIdle, NOTHING, None));
    assert!(a.rig.process().requests("session/prompt").is_empty());
}

#[test]
fn codex_acting_off_after_spawn_is_unsure() {
    let c = codex("cut");
    c.s.spawner.push(FakeRun::held(&[DONE]));
    let acting = c.s.acting.clone();
    c.s.spawner.on_spawn(Box::new(move || {
        acting.set(false);
    }));
    let row = c.b.send(&c.id, "go");
    c.b.postmen.postman(&row.session).pass(c.b.at(T0));
    assert_eq!(
        c.b.state(&row.id),
        Some((State::Unsure, Some(Why::Restart)))
    );
    assert!(c.b.removed().is_empty());
    assert_eq!(c.s.spawner.processes()[0].interrupts(), 1);
    c.s.idle();
}

#[test]
fn not_allowed_waits_without_note() {
    let c = codex("not-allowed");
    let row = c.b.send(&c.id, "hi");
    let taken = c.b.outbox.store().take(&row.id, T0).unwrap().unwrap();
    c.s.acting.set(false);
    let (end, tried, note) = c.courier.deliver(&taken, false);
    assert_eq!((&end, tried, &note), (&TryEnd::NotIdle, NOTHING, &None));
    assert_eq!(
        after(&end, tried, taken.tries, T0),
        After::Wait {
            why: Why::Turn,
            next_ms: None
        }
    );
    assert!(c.s.spawner.specs().is_empty());

    let a = agy_on(agy_t::rig(true));
    let row = a.b.send(ROW, "hi");
    let taken = a.b.outbox.store().take(&row.id, T0).unwrap().unwrap();
    a.rig.acting.set(false);
    let (end, tried, note) = a.courier.deliver(&taken, false);
    assert_eq!((end, tried, note), (TryEnd::NotIdle, NOTHING, None));
    assert!(a.rig.spawner.calls().is_empty());
}

#[test]
fn held_agy_session_is_not_taken_each_second() {
    let a = agy();
    let row = a.b.send(ROW, "hi");
    let finds = Arc::new(AtomicUsize::new(0));
    let counted = finds.clone();
    a.rig.ops.elsewhere().set_finder(
        Arc::new(move |_| {
            counted.fetch_add(1, Ordering::SeqCst);
            Some(Holder {
                pid: 4242,
                delegation: true,
            })
        }),
        Duration::from_secs(60),
    );
    let mut p = a.b.postmen.postman(&row.session);
    for tick in 0..3 {
        p.pass(a.b.at(T0 + tick * 1_000));
    }
    let kept = a.b.row(&row.id).unwrap();
    assert_eq!(
        (kept.state, kept.why, kept.tries),
        (State::Waiting, Some(Why::Turn), 0)
    );
    assert_eq!(finds.load(Ordering::SeqCst), 1, "the held state is cached");
    assert!(a.rig.spawner.calls().is_empty());
}

#[test]
fn agy_slow_delivery_keeps_stop_made_during_load() {
    let (a, load) = agy_holding(None, Duration::from_secs(10));
    let old =
        a.b.outbox
            .store()
            .record_stop(
                ROW,
                100,
                crate::control_stops::StopBy::User {
                    via: Some("chat".into()),
                },
            )
            .unwrap();
    let row = a.b.send(ROW, "hi");
    let mut p = a.b.postmen.postman(&row.session);
    let at = a.b.at(T0);
    let passing = std::thread::spawn(move || p.pass(at));
    let request = wait_for_load(&load);
    let newer =
        a.b.outbox
            .store()
            .record_stop(
                ROW,
                200,
                crate::control_stops::StopBy::User {
                    via: Some("app".into()),
                },
            )
            .unwrap();
    assert_ne!(newer.seq, old.seq);
    a.rig
        .process()
        .push(&json!({"jsonrpc": "2.0", "id": request["id"], "result": {}}));
    passing.join().unwrap();
    assert_eq!(
        a.b.outbox.store().stop_record(ROW).unwrap(),
        Some(newer),
        "a stop made during slow delivery must not be cleared"
    );
}

#[test]
fn agent_queued_delivery_keeps_user_stop_and_user_delivery_clears_it() {
    let a = agy();
    let user_stop =
        a.b.outbox
            .store()
            .record_stop(
                ROW,
                100,
                crate::control_stops::StopBy::User {
                    via: Some("app".into()),
                },
            )
            .unwrap();
    let agent_row =
        a.b.outbox
            .send(&crate::outbox_ops::SendArgs {
                id: ROW.to_string(),
                text: "from agent".to_string(),
                clear_box: false,
                options: Some(json!({"by": "parent"})),
                via: notchling_engine::outbox::Via::Agent,
            })
            .unwrap();
    let taken = a.b.outbox.store().take(&agent_row.id, T0).unwrap().unwrap();
    assert_eq!(a.courier.deliver(&taken, false).0, TryEnd::Ok);
    assert_eq!(
        a.b.outbox.store().stop_record(ROW).unwrap(),
        Some(user_stop),
        "agent delivery must never clear user's stop"
    );
    let a2 = agy();
    let user_stop2 =
        a2.b.outbox
            .store()
            .record_stop(
                ROW,
                100,
                crate::control_stops::StopBy::User {
                    via: Some("app".into()),
                },
            )
            .unwrap();
    let user_row = a2.b.send(ROW, "from user");
    let taken =
        a2.b.outbox
            .store()
            .take(&user_row.id, T0 + 1)
            .unwrap()
            .unwrap();
    assert_eq!(a2.courier.deliver(&taken, false).0, TryEnd::Ok);
    assert_eq!(
        user_stop2.by,
        crate::control_stops::StopBy::User {
            via: Some("app".into())
        }
    );
    assert_eq!(a2.b.outbox.store().stop_record(ROW).unwrap(), None);
}
