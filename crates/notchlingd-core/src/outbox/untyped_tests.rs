use super::*;
use crate::acting_ops_tests::app;
use crate::op_group::OpGroup;
use notchling_local_api::ops;
use serde_json::json;
use std::sync::Mutex;
use std::time::{Duration, Instant};

const TEXT: &str = "are you there?";

fn finished(r: &Rig) -> (Row, Postman) {
    dies(r, "done");
    (r.send("job-idle", TEXT), r.postmen.postman(IDLE))
}

fn sending(r: &Rig) -> Vec<(Value, Value)> {
    let all = r.room.named("outbox.changed").into_iter();
    all.map(|told| told["row"].clone())
        .filter(|row| row["state"] == "sending")
        .map(|row| (row["why"].clone(), row["takeBack"].clone()))
        .collect()
}

fn meanwhile<T: Send + 'static>(
    r: &Rig,
    does: impl FnOnce(&Parts) -> T + Send + 'static,
) -> Arc<Mutex<Option<T>>> {
    let (heard, parts) = (Arc::new(Mutex::new(None)), Parts::of(r));
    let said = heard.clone();
    *r.launched.during.lock().unwrap() = Some(Box::new(move || {
        *said.lock().unwrap() = Some(does(&parts));
        runs(&parts.files);
        parts.files.set_status(IDLE, "idle");
    }));
    heard
}

struct Parts {
    outbox: Arc<crate::outbox_ops::OutboxOps>,
    files: Arc<FakeFiles>,
}

impl Parts {
    fn of(r: &Rig) -> Parts {
        Parts {
            outbox: r.ops.clone(),
            files: r.files.clone(),
        }
    }
}

#[test]
fn a_row_offers_take_back_while_its_session_is_woken_and_no_more_once_it_is_typed() {
    let r = rig();
    let (row, mut p) = finished(&r);
    meanwhile(&r, |_| ());
    p.pass(r.at(T0));
    let said = [
        (json!("waking"), json!(true)),
        (json!("waking"), Value::Null),
    ];
    assert_eq!(sending(&r), said);
    assert_eq!((typed_times(&r, TEXT), r.row(&row.id)), (1, None));
}

#[test]
fn a_message_to_a_session_that_runs_never_offers_take_back() {
    let r = rig();
    r.send("job-idle", TEXT);
    r.postmen.postman(IDLE).pass(r.at(T0));
    assert_eq!(sending(&r), [(Value::Null, Value::Null)]);
    assert_eq!(typed_times(&r, TEXT), 1);
}

#[test]
fn an_edit_of_other_words_leaves_the_message_on_its_way() {
    let r = rig();
    let (row, mut p) = finished(&r);
    let args = json!({"id": row.id, "text": "new words", "from": "older words"});
    let said = meanwhile(&r, move |parts| {
        parts.outbox.call(&app(), ops::OUTBOX_EDIT, &args)
    });
    p.pass(r.at(T0));
    let refused = said.lock().unwrap().take().unwrap().unwrap_err();
    assert_eq!(refused.message, notchling_engine::outbox::CHANGED);
    assert_eq!((typed_times(&r, TEXT), r.row(&row.id)), (1, None));
}

#[test]
fn an_agent_takes_its_message_back_while_the_session_is_woken() {
    let r = rig();
    let (row, mut p) = finished(&r);
    let id = row.id.clone();
    let said = meanwhile(&r, move |parts| {
        let row = parts.outbox.store().get(&id).unwrap().unwrap();
        parts.outbox.unsay_row(&row)
    });
    p.pass(r.at(T0));
    let unsaid = said.lock().unwrap().take().unwrap().unwrap();
    assert_eq!(unsaid, json!({"unsaid": true}));
    assert_eq!((respawns(&r), typed_times(&r, TEXT)), (1, 0));
    assert_eq!((r.row(&row.id), noted(&r).len()), (None, 0));
}

#[test]
fn a_message_taken_back_before_the_wake_begins_starts_nothing() {
    let r = rig();
    let (row, mut p) = finished(&r);
    let typing = r.acting.typing_locks().for_job(IDLE);
    let held = typing.lock().unwrap();
    std::thread::scope(|scope| {
        let now = r.at(T0);
        let passed = scope.spawn(move || p.pass(now));
        let deadline = Instant::now() + Duration::from_secs(10);
        while r.row(&row.id).unwrap().state != State::Sending {
            assert!(Instant::now() < deadline, "never sent");
            std::thread::sleep(Duration::from_millis(2));
        }
        let args = json!({"id": row.id});
        let removed = r.ops.call(&app(), ops::OUTBOX_REMOVE, &args);
        drop(held);
        passed.join().unwrap();
        assert_eq!(removed.unwrap(), json!({"removed": true}));
    });
    assert_eq!((respawns(&r), r.attaches()), (0, 0));
    assert_eq!((r.row(&row.id), typed_times(&r, TEXT)), (None, 0));
}
