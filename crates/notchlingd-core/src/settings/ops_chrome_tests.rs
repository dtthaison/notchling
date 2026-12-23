use super::*;

#[test]
fn codex_uses_chrome_is_refused_for_an_agent_while_codex_network_is_off() {
    let r = rig("chrome-needs-network");
    Settings::open(&r.tmp.path("data/settings.json"))
        .unwrap()
        .set("codexNetwork", json!(false))
        .unwrap();
    let e = r
        .call(
            &agent(),
            ops::SETTINGS_SET,
            json!({"key": "codexUseChrome", "value": true}),
        )
        .unwrap_err();
    assert_eq!(e.code, ErrorCode::Forbidden);
    assert!(
        e.message.contains("Allow network in Codex turns"),
        "{}",
        e.message
    );
    assert!(r.stored("codexUseChrome").is_none());
    assert!(r.inbox.items().is_empty(), "nothing is asked");
    assert_eq!(r.results(), vec!["refused"]);
    let off = r
        .call(
            &agent(),
            ops::SETTINGS_SET,
            json!({"key": "codexUseChrome", "value": false}),
        )
        .unwrap();
    assert_ne!(off["state"], "refused");
    let by_user = r
        .call(
            &app(),
            ops::SETTINGS_SET,
            json!({"key": "codexUseChrome", "value": true}),
        )
        .unwrap();
    assert_eq!(by_user["state"], "applied");
}

#[test]
fn codex_uses_chrome_is_still_asked_while_codex_network_is_on() {
    let r = rig("chrome-with-network");
    let asked = r
        .call(
            &agent(),
            ops::SETTINGS_SET,
            json!({"key": "codexUseChrome", "value": true}),
        )
        .unwrap();
    assert_ne!(asked["state"], "applied", "{asked}");
    assert!(r.stored("codexUseChrome").is_none());
}
