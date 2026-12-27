use super::*;
use crate::acting_ops_tests::app;
use crate::op_group::OpGroup;
use notchling_engine::outbox::CHANGED;
use notchling_local_api::{ops, ApiError};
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
    assert_eq!(refused.message, CHANGED);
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

const NEXT: &str = "then tidy up";
const LAST: &str = "and say when";
const THREE: [&str; 3] = [TEXT, NEXT, LAST];

type Does = fn(&Parts, &str) -> Result<Value, ApiError>;

fn joined_words() -> String {
    THREE.join("\n\n")
}

fn pulled_from_three(apart: bool, does: Does) -> (Rig, Postman, Result<Value, ApiError>) {
    let r = rig();
    let (first, mut p) = finished(&r);
    let others = [NEXT, LAST].map(|text| r.send("job-idle", text).id);
    let id = first.id.clone();
    let said = meanwhile(&r, move |parts| {
        let rows = parts.outbox.store().list(None).unwrap();
        assert_eq!((rows.len(), rows[0].joined), (1, 3), "they go together");
        does(parts, &id)
    });
    p.pass(r.at(T0));
    let shown = r.room.named("outbox.changed");
    let back = |id: &String| {
        let mine = shown.iter().filter(|told| told["row"]["id"] == **id);
        mine.count() > 1
    };
    let said = said.lock().unwrap().take().unwrap();
    assert_eq!(others.iter().any(back), apart, "they are shown again");
    assert_eq!(others.iter().all(back), apart, "they are shown again");
    (r, p, said)
}

fn typed_each(r: &Rig) -> [usize; 3] {
    THREE.map(|text| typed_times(r, text))
}

fn call(parts: &Parts, op: &str, args: Value) -> Result<Value, ApiError> {
    parts.outbox.call(&app(), op, &args)
}

#[test]
fn removing_a_message_others_were_joined_to_leaves_the_others_in_their_order() {
    let removes: [Does; 2] = [
        |parts, id| call(parts, ops::OUTBOX_REMOVE, json!({"id": id})),
        |parts, id| {
            let args = json!({"id": id, "from": TEXT});
            call(parts, ops::OUTBOX_REMOVE, args)
        },
    ];
    for remove in removes {
        let (r, _p, said) = pulled_from_three(true, remove);
        assert_eq!(said.unwrap(), json!({"removed": true}));
        assert_eq!(typed_each(&r), [0, 1, 1]);
        assert!(r.typed().contains(&format!("{NEXT}\n\n{LAST}")));
        assert!(r.ops.store().list(None).unwrap().is_empty());
    }
}

#[test]
fn removing_the_joined_words_takes_them_all_back() {
    let (r, mut p, said) = pulled_from_three(false, |parts, id| {
        let args = json!({"id": id, "from": joined_words()});
        call(parts, ops::OUTBOX_REMOVE, args)
    });
    assert_eq!(said.unwrap(), json!({"removed": true}));
    assert!(r.ops.store().list(None).unwrap().is_empty());
    p.pass(r.at(T0 + 60_000));
    assert_eq!((respawns(&r), typed_each(&r)), (1, [0; 3]));
}

#[test]
fn removing_words_the_message_no_longer_has_removes_nothing() {
    let (r, _p, said) = pulled_from_three(false, |parts, id| {
        let args = json!({"id": id, "from": "older words"});
        call(parts, ops::OUTBOX_REMOVE, args)
    });
    assert_eq!(said.unwrap_err().message, CHANGED);
    assert_eq!(typed_each(&r), [1; 3]);
    let row = r.send("job-idle", TEXT);
    let args = json!({"id": row.id, "from": "older words"});
    let refused = r.ops.call(&app(), ops::OUTBOX_REMOVE, &args);
    assert_eq!(refused.unwrap_err().message, CHANGED);
    assert!(r.row(&row.id).is_some(), "it still waits");
}

fn joined_and_not_woken() -> (Rig, Row, Postman) {
    let r = refusing(CANT_WAKE, NO_JOB);
    dies(&r, "done");
    let [first, ..] = THREE.map(|text| r.send("job-idle", text));
    let mut p = r.postmen.postman(IDLE);
    p.pass(r.at(T0));
    let row = r.row(&first.id).unwrap();
    assert_eq!(row.state, State::Waiting);
    assert_eq!((row.text.as_str(), row.joined), (&*joined_words(), 3));
    (r, row, p)
}

#[test]
fn a_hold_on_a_joined_message_that_waits_holds_all_of_it() {
    let (r, row, mut p) = joined_and_not_woken();
    let hold = |on: bool| {
        let args = json!({"id": row.id, "on": on});
        r.ops.call(&app(), ops::OUTBOX_HOLD, &args).unwrap()
    };
    assert_eq!(hold(true), json!({"held": true}));
    let rows = r.ops.store().list(None).unwrap();
    assert_eq!((rows.len(), rows[0].joined), (1, 3));
    assert!(rows[0].hold_ms.is_some());
    p.pass(r.at(T0 + 60_000));
    assert_eq!((respawns(&r), typed_each(&r)), (1, [0; 3]));
}

#[test]
fn a_joined_message_whose_wake_failed_goes_by_the_words_its_reader_saw() {
    for (from, left) in [
        (joined_words(), vec![]),
        (TEXT.to_string(), vec![NEXT, LAST]),
    ] {
        let (r, row, _p) = joined_and_not_woken();
        let args = json!({"id": row.id, "from": from});
        let removed = r.ops.call(&app(), ops::OUTBOX_REMOVE, &args);
        assert_eq!(removed.unwrap(), json!({"removed": true}));
        let rows = r.ops.store().list(None).unwrap();
        let texts: Vec<_> = rows.iter().map(|row| row.text.as_str()).collect();
        assert_eq!(texts, left);
    }
}

#[test]
fn taking_back_the_latest_message_takes_all_that_were_joined_in_it() {
    let (r, _p, said) =
        pulled_from_three(false, |parts, _| parts.outbox.take_back_latest("job-idle"));
    assert_eq!(said.unwrap(), json!({"taken": true}));
    assert_eq!((respawns(&r), typed_each(&r)), (1, [0; 3]));
    assert!(r.ops.store().list(None).unwrap().is_empty());
}

#[test]
fn an_edit_of_a_message_others_were_joined_to_changes_only_that_one() {
    let edits: [Does; 2] = [
        |parts, id| {
            let args = json!({"id": id, "text": "new words"});
            call(parts, ops::OUTBOX_EDIT, args)
        },
        |parts, id| {
            let args = json!({"id": id, "text": "new words", "from": TEXT});
            call(parts, ops::OUTBOX_EDIT, args)
        },
    ];
    for edit in edits {
        let (r, _p, said) = pulled_from_three(true, edit);
        assert_eq!(said.unwrap(), json!({"edited": true}));
        assert_eq!(typed_each(&r), [0, 1, 1]);
        let all = format!("new words\n\n{NEXT}\n\n{LAST}");
        assert!(r.typed().contains(&all), "{}", r.typed());
    }
}

#[test]
fn an_edit_of_the_joined_words_changes_them_all() {
    let r = rig();
    let (first, mut p) = finished(&r);
    r.send("job-idle", NEXT);
    let from = format!("{TEXT}\n\n{NEXT}");
    let args = json!({"id": first.id, "text": "new words", "from": from});
    let said = meanwhile(&r, move |parts| call(parts, ops::OUTBOX_EDIT, args));
    p.pass(r.at(T0));
    let said = said.lock().unwrap().take().unwrap();
    assert_eq!(said.unwrap(), json!({"edited": true}));
    assert_eq!((typed_each(&r), typed_times(&r, "new words")), ([0; 3], 1));
}

#[test]
fn a_hold_on_a_message_others_were_joined_to_holds_that_one_and_the_rest_stay_behind_it() {
    let (r, mut p, said) = pulled_from_three(true, |parts, id| {
        call(parts, ops::OUTBOX_HOLD, json!({"id": id, "on": true}))
    });
    assert_eq!(said.unwrap(), json!({"held": true}));
    let rows = r.ops.store().list(None).unwrap();
    let shown: Vec<_> = rows
        .iter()
        .map(|row| (row.text.as_str(), row.joined, row.hold_ms.is_some()))
        .collect();
    let each = [(TEXT, 0, true), (NEXT, 0, false), (LAST, 0, false)];
    assert_eq!((shown.as_slice(), typed_each(&r)), (&each[..], [0; 3]));
    let freed = json!({"id": rows[0].id, "on": false});
    r.ops.call(&app(), ops::OUTBOX_HOLD, &freed).unwrap();
    p.pass(r.at(T0 + 1_000));
    assert_eq!(typed_each(&r), [1; 3]);
    assert!(r.typed().contains(&joined_words()));
}
