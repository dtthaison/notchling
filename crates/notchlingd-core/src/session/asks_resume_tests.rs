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
    r.call(ops::SESSION_HALT, json!({"id": "kid-row", "how": "stop"}))
        .unwrap();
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
