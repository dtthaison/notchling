use super::*;

fn tooled(r: &Rig, id: &str, tool: &'static str) {
    r.dir.sessions.lock().unwrap().insert(
        id.to_string(),
        Target {
            tool,
            ..target(id, "/work/a")
        },
    );
}

#[test]
fn chrome_on_a_codex_session_asks_and_a_yes_sets_it_for_the_next_turn() {
    let r = rig("acts-codex-chrome");
    tooled(&r, "codex-kid", "codex");
    let reply = r
        .call(ops::SESSION_BROWSE, json!({"id": "codex-kid", "on": true}))
        .unwrap();
    assert_eq!(reply["applies"], json!("next_turn"));
    let card = r.card_of(&reply);
    let change = r.consent.store().get(&card).unwrap().unwrap().change;
    assert_eq!(change["message"], "Chrome on from the next turn");
    assert!(r.calls.lock().unwrap().is_empty(), "nothing before a yes");
    assert_eq!(r.allow(&card, "mac").state.as_str(), "applied");
    let calls = r.calls.lock().unwrap().clone();
    assert_eq!(
        calls,
        [(
            ops::CODEX_CHROME.to_string(),
            json!({"id": "codex-kid", "on": true})
        )]
    );
}

#[test]
fn chrome_on_an_antigravity_session_is_refused_before_any_card() {
    let r = rig("acts-agy-chrome");
    tooled(&r, "agy-kid", "antigravity");
    let e = r
        .call(ops::SESSION_BROWSE, json!({"id": "agy-kid", "on": true}))
        .unwrap_err();
    assert_eq!(e.code, ErrorCode::BadRequest);
    assert_eq!(r.cards(), 0);
}
