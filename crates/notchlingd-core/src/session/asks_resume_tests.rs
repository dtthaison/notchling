use super::*;

fn over(r: &Rig, state: TargetState) {
    let kid = Target {
        state,
        also: vec!["kid-job".to_string()],
        ..target("kid-row", "/work/a")
    };
    let mut sessions = r.dir.sessions.lock().unwrap();
    sessions.insert("kid-row".to_string(), kid);
}

fn resumed(r: &Rig) -> Result<Value, ApiError> {
    r.call(ops::SESSION_RESUME, json!({"id": "kid-row"}))
}

#[test]
fn a_child_the_user_stopped_comes_back_only_with_a_card() {
    let r = rig("resume-user-stopped");
    r.make_child("kid-job", "parent");
    over(&r, TargetState::Stopped);
    let asked = resumed(&r).unwrap();
    assert!(r.ops_run().is_empty(), "nothing before the card");
    let card = r.card_of(&asked);
    assert_eq!(r.allow(&card, "mac").state.as_str(), "applied");
    assert_eq!(r.ops_run(), [ops::SESSION_RESUME]);
}

#[test]
fn a_child_its_parent_stopped_or_that_is_done_comes_back_freely() {
    let r = rig("resume-parent-stopped");
    r.make_child("kid-job", "parent");
    over(&r, TargetState::Running);
    let dir = r.dir.clone();
    *r.during.lock().unwrap() = Some(Box::new(move |_| {
        *dir.stop.lock().unwrap() = Some("at 5".into());
        None
    }));
    halted(&r);
    over(&r, TargetState::Stopped);
    assert_eq!(resumed(&r).unwrap()["free"], json!(true), "its own stop");

    let r = rig("resume-child-done");
    r.make_child("kid-job", "parent");
    over(&r, TargetState::Resumable);
    assert_eq!(resumed(&r).unwrap()["free"], json!(true), "it is done");
    assert_eq!(r.cards(), 0);
}

#[test]
fn a_session_nobody_can_tell_about_gets_its_own_sentence() {
    let r = rig("resume-unsure");
    r.make_child("kid-job", "parent");
    over(&r, TargetState::Unsure);
    let e = resumed(&r).unwrap_err();
    assert_eq!(
        (e.code, reason(&e).as_str(), e.message.as_str()),
        (
            ErrorCode::BadRequest,
            "usage",
            "Notchling can't tell whether this session is still running."
        )
    );
    assert_eq!(r.cards(), 0);
    assert!(r.ops_run().is_empty());
}

fn halted(r: &Rig) {
    r.call(ops::SESSION_HALT, json!({"id": "kid-row", "how": "stop"}))
        .unwrap();
}

#[test]
fn a_stop_on_a_child_the_user_stopped_already_is_not_the_parents_stop() {
    let r = rig("resume-stopped-twice");
    r.make_child("kid-job", "parent");
    over(&r, TargetState::Stopped);
    halted(&r);
    assert!(resumed(&r).unwrap()["free"].is_null(), "a card");
    assert_eq!(r.cards(), 1);
    assert_eq!(r.ops_run(), [ops::SESSION_STOP]);
}

#[test]
fn a_child_its_parent_stopped_goes_by_its_row_id_too() {
    let r = rig("remove-by-row");
    r.make_child("kid-job", "parent");
    over(&r, TargetState::Running);
    halted(&r);
    let gone = r.call(ops::SESSION_DISCARD, json!({"id": "kid-row"}));
    assert_eq!(gone.unwrap()["free"], json!(true));
    assert!(r.asks.children().get("kid-job").is_none());
}

fn stopped_at(r: &Rig, stop: Option<&str>) {
    *r.dir.stop.lock().unwrap() = stop.map(String::from);
    let state = match stop {
        Some(_) => TargetState::Stopped,
        None => TargetState::Running,
    };
    over(r, state);
}

fn stopped_by_its_parent(tag: &str, stop: Option<&'static str>) -> Rig {
    let r = rig(tag);
    r.make_child("kid-job", "parent");
    stopped_at(&r, None);
    let dir = r.dir.clone();
    *r.during.lock().unwrap() = Some(Box::new(move |op| {
        if op == ops::SESSION_STOP {
            *dir.stop.lock().unwrap() = stop.map(String::from);
        }
        None
    }));
    halted(&r);
    r
}

#[test]
fn the_parents_stop_counts_only_for_that_very_stop() {
    let r = stopped_by_its_parent("resume-same-stop", Some("at 5"));
    stopped_at(&r, Some("at 5"));
    assert_eq!(resumed(&r).unwrap()["free"], json!(true), "its own stop");
    for (tag, told, now) in [("another", Some("at 5"), "at 9"), ("no-data", None, "at 5")] {
        for op in [ops::SESSION_RESUME, ops::SESSION_DISCARD] {
            let r = stopped_by_its_parent(&format!("stop-{tag}-{op}"), told);
            stopped_at(&r, None);
            stopped_at(&r, Some(now));
            let asked = r.call(op, json!({"id": "kid-row"})).unwrap();
            r.card_of(&asked);
            assert_eq!(r.ops_run(), [ops::SESSION_STOP], "{tag} {op}");
        }
    }
}

#[test]
fn a_child_that_runs_again_after_its_parents_stop_is_not_removed() {
    let r = stopped_by_its_parent("remove-runs-again", Some("at 5"));
    stopped_at(&r, None);
    let e = r
        .call(ops::SESSION_DISCARD, json!({"id": "kid-row"}))
        .unwrap_err();
    assert_eq!(e.message, "Stop that session first.");
}

#[test]
fn a_stop_of_a_child_on_a_card_is_not_its_parents_stop() {
    let r = rig("resume-card-stop");
    r.make_child("kid-job", "somebody");
    stopped_at(&r, None);
    let asked = r
        .call(ops::SESSION_HALT, json!({"id": "kid-row", "how": "stop"}))
        .unwrap();
    let card = r.card_of(&asked);
    assert_eq!(r.allow(&card, "mac").state.as_str(), "applied");
    let kid = r.asks.children().get("kid-job").unwrap();
    assert_eq!((kid.stopped_ms, kid.stop), (None, None));
}

#[test]
fn a_conversation_that_went_on_elsewhere_is_named_and_gets_no_card() {
    let r = rig("resume-went-on");
    r.make_child("kid-job", "parent");
    over(&r, TargetState::Continued);
    *r.dir.later.lock().unwrap() = Some(Later {
        id: "new-row".into(),
        name: "lane copy".into(),
    });
    let e = resumed(&r).unwrap_err();
    assert_eq!(e.message, "This conversation continued in lane copy.");
    assert_eq!(field(&e, "continuedIn")["id"], "new-row");
    assert_eq!(r.cards(), 0);
    assert!(r.ops_run().is_empty());
}
