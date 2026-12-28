use super::*;
use crate::acting_ops_tests::app;
use notchling_local_api::ops::SESSION_STOP;
use serde_json::json;

const AT_THE_STOP: [&str; 6] = ["done", "working", "blocked", "failed", "idle", ""];

fn stopped_here(r: &Rig) {
    let stop = json!({"id": "job-idle"});
    r.acting.call(&app(), SESSION_STOP, &stop).unwrap();
    let mut runs = r.launched.runs.lock().unwrap();
    assert_eq!(runs.remove(0)[1], "stop");
}

fn comes_up(r: &Rig) {
    during_the_respawn(r, |files| {
        runs(files);
        files.set_status(IDLE, "idle");
    });
}

#[test]
fn a_session_the_user_stopped_is_woken_only_by_their_press_whatever_its_file_says() {
    let cases = AT_THE_STOP.map(|left| [(left, false), (left, true)]);
    for (left, mac_died) in cases.concat() {
        let r = rig();
        let case = format!("{left:?}, the mac died: {mac_died}");
        stopped_here(&r);
        dies(&r, left);
        let row = r.send("job-idle", "are you there?");
        let mut p = match mac_died {
            true => r.restarted().postman(IDLE),
            false => r.postmen.postman(IDLE),
        };
        for at in [0, SECOND, WAKE_AFTER_MS, 2 * WAKE_AFTER_MS] {
            p.pass(r.at(T0 + at));
        }
        assert_eq!((respawns(&r), r.attaches()), (0, 0), "{case}");
        assert_eq!(r.row(&row.id).unwrap().state, State::Stopped, "{case}");
        comes_up(&r);
        resend(&r, &row.id).unwrap();
        let mut p = r.postmen.postman(IDLE);
        p.pass(r.at(T0 + 3 * WAKE_AFTER_MS));
        assert_eq!((respawns(&r), r.attaches()), (1, 1), "{case}");
        assert_eq!(typed_times(&r, "are you there?"), 1, "{case}");
        assert_eq!(r.row(&row.id), None, "{case}");
    }
}

#[test]
fn a_message_types_nothing_into_a_session_that_is_being_stopped() {
    let r = rig();
    let row = r.send("job-idle", "are you there?");
    let mut p = r.postmen.postman(IDLE);
    let at = r.at(T0);
    *r.launched.during.lock().unwrap() = Some(Box::new(move || {
        p.pass(at);
    }));
    stopped_here(&r);
    assert_eq!((respawns(&r), r.attaches()), (0, 0));
    dies(&r, "done");
    let mut p = r.postmen.postman(IDLE);
    p.pass(r.at(T0 + SECOND));
    p.pass(r.at(T0 + 20 * SECOND));
    assert_eq!((respawns(&r), r.attaches()), (0, 0));
    assert_eq!(r.row(&row.id).unwrap().state, State::Stopped);
}

#[test]
fn a_message_that_looks_while_the_stop_is_running_wakes_nothing() {
    let r = rig();
    let row = r.send("job-idle", "are you there?");
    let (files, at) = (r.files.clone(), r.at(T0));
    let mut p = r.postmen.postman(IDLE);
    *r.launched.during.lock().unwrap() = Some(Box::new(move || {
        files.set_state(IDLE, "done");
        files.processes.lock().unwrap().remove(IDLE);
        p.pass(at);
    }));
    stopped_here(&r);
    assert_eq!((respawns(&r), r.attaches()), (0, 0));
    assert_eq!(r.row(&row.id).unwrap().state, State::Stopped);
}

#[test]
fn resume_and_send_ends_the_stop_also_when_only_the_attach_woke_the_session() {
    for refuses in [false, true] {
        let r = rig();
        stopped_here(&r);
        dies(&r, "done");
        let first = r.send("job-idle", "first");
        let mut p = r.postmen.postman(IDLE);
        p.pass(r.at(T0));
        assert_eq!(r.row(&first.id).unwrap().state, State::Stopped);
        r.launched.refuses.store(refuses, Ordering::SeqCst);
        resend(&r, &first.id).unwrap();
        p.pass(r.at(T0 + SECOND));
        assert_eq!(typed_times(&r, "first"), 1, "{refuses}");
        r.launched.refuses.store(false, Ordering::SeqCst);
        let second = r.send("job-idle", "second");
        p.pass(r.at(T0 + 2 * SECOND));
        assert_eq!(typed_times(&r, "second"), 1, "{refuses}: nothing to ask");
        assert_eq!(r.row(&second.id), None, "{refuses}");
    }
}
