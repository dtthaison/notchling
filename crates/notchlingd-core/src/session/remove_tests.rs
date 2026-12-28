use super::*;

const ID: &str = "agy:d67413c2-a0f3-4381-8a8e-e98b541d6d76";

fn row(state: TargetState) -> Target {
    Target {
        id: ID.to_string(),
        tool: "antigravity",
        folder: "/work/removed-folder".to_string(),
        name: "agy session".to_string(),
        remote: false,
        state,
        also: Vec::new(),
    }
}

fn listed(tag: &str) -> Rig {
    let r = rig(tag);
    r.dir
        .gone
        .lock()
        .unwrap()
        .insert("/work/removed-folder".to_string());
    r.dir
        .sessions
        .lock()
        .unwrap()
        .insert(ID.to_string(), row(TargetState::Resumable));
    r
}

#[test]
fn removing_an_antigravity_session_opens_the_same_card_and_runs_the_remove() {
    let r = listed("agy-remove");
    let would = r
        .call(ops::SESSION_DISCARD, json!({"id": ID, "dryRun": true}))
        .unwrap();
    assert_eq!(would["would"], "ask", "{would}");
    assert_eq!(r.cards(), 0);
    let said = r.call(ops::SESSION_DISCARD, json!({"id": ID})).unwrap();
    let facts = said["request"]["facts"].as_array().unwrap();
    let lines: Vec<&str> = facts.iter().filter_map(|f| f["line"].as_str()).collect();
    assert_eq!(
        lines,
        ["consent-session-remove", "consent-session-remove-kept"],
        "it says the conversation is kept, not that it goes for good"
    );
    assert_eq!(facts[1]["args"], json!({"tool": "antigravity"}));
    let card = r.card_of(&said);
    assert_eq!(r.allow(&card, "mac").state.as_str(), "applied");
    assert_eq!(r.ops_run(), [ops::SESSION_REMOVE]);
    assert_eq!(r.calls.lock().unwrap()[0].1, json!({"id": ID}));
}

#[test]
fn an_antigravity_session_that_runs_is_refused_before_any_card() {
    let r = listed("agy-remove-running");
    r.dir.busy.lock().unwrap().insert(ID.to_string());
    for args in [json!({"id": ID}), json!({"id": ID, "dryRun": true})] {
        let e = r.call(ops::SESSION_DISCARD, args).unwrap_err();
        assert_eq!(e.code, ErrorCode::BadRequest);
        assert_eq!(reason(&e), "usage");
        assert_eq!(e.message, "That session is still running.");
    }
    assert_eq!(r.cards(), 0);
    assert!(r.ops_run().is_empty());
}
