use super::tests::{agent, ask, asked, rig, Rig};
use super::*;
use notchling_engine::inbox::ActionId;

fn stored(r: &Rig, key: &str) -> Option<Value> {
    Settings::open(&r.tmp.path("data/settings.json"))
        .unwrap()
        .raw(key)
        .cloned()
}

#[test]
fn the_delegation_keys_are_listed_on_and_asked_for() {
    let r = rig("delegate-list");
    let list = r.call(&agent(), ops::SETTINGS_LIST, json!({})).unwrap();
    for (key, title) in [
        ("delegateCodex", "Delegate to Codex"),
        ("delegateAgy", "Delegate to Antigravity"),
        ("delegateClaude", "Delegate to Claude"),
        ("delegateAgent", "Delegate to Notchling Agent"),
    ] {
        let item = list["settings"]
            .as_array()
            .unwrap()
            .iter()
            .find(|e| e["key"] == key)
            .unwrap_or_else(|| panic!("{key} is not listed"));
        assert_eq!(item["class"], "ask", "{key}");
        assert_eq!(item["kind"], "bool", "{key}");
        assert_eq!(item["title"], title, "{key}");
        assert_eq!(item["default"], true, "{key}");
        assert_eq!(item["value"], true, "{key}");
    }
}

#[test]
fn an_agent_turns_a_delegation_switch_off_at_once_with_no_card() {
    let r = rig("delegate-off");
    let reply = r
        .call(
            &agent(),
            ops::SETTINGS_SET,
            json!({"key": "delegateCodex", "value": false}),
        )
        .unwrap();
    assert_eq!(reply["state"], "applied");
    assert_eq!(reply["changed"], true);
    assert_eq!(stored(&r, "delegateCodex"), Some(json!(false)));
    assert!(r.inbox.items().is_empty(), "turning off asks nobody");
    assert_eq!(
        r.room.named(topics::SETTINGS_CHANGED),
        vec![json!({"key": "delegateCodex", "value": false, "by": "agent"})]
    );
}

#[test]
fn an_agent_turning_a_delegation_switch_on_asks_the_user_first() {
    let r = rig("delegate-on");
    r.app_follows_the_inbox();
    r.call(
        &app_caller(),
        ops::SETTINGS_SET,
        json!({"key": "delegateAgy", "value": false}),
    )
    .unwrap();
    assert_eq!(stored(&r, "delegateAgy"), Some(json!(false)));
    let id = ask(&r, "delegateAgy", json!(true));
    assert_eq!(
        stored(&r, "delegateAgy"),
        Some(json!(false)),
        "nothing changes before the user allows"
    );
    r.inbox
        .decide(&r.item_id(&id), ActionId::Allow, "mac")
        .unwrap();
    let done = asked(&r, &id);
    assert_eq!(done["state"], "applied", "{done}");
    assert_eq!(stored(&r, "delegateAgy"), Some(json!(true)));
}

#[test]
fn a_dry_run_says_a_turn_off_applies_and_a_turn_on_asks() {
    let r = rig("delegate-dry");
    let off = r
        .call(
            &agent(),
            ops::SETTINGS_SET,
            json!({"key": "delegateClaude", "value": false, "dryRun": true}),
        )
        .unwrap();
    assert_eq!(off["would"], "apply");
    assert_eq!(stored(&r, "delegateClaude"), None);
    let on = r
        .call(
            &agent(),
            ops::SETTINGS_SET,
            json!({"key": "delegateClaude", "value": true, "dryRun": true}),
        )
        .unwrap();
    assert_eq!(on["would"], "ask");
}

#[test]
fn the_account_lists_are_never_set_by_an_agent() {
    let r = rig("delegate-accounts-never");
    let list = r.call(&agent(), ops::SETTINGS_LIST, json!({})).unwrap();
    for key in [
        "delegateClaudeAccounts",
        "delegateCodexAccounts",
        "delegateAgyAccounts",
    ] {
        let item = list["settings"]
            .as_array()
            .unwrap()
            .iter()
            .find(|e| e["key"] == key)
            .unwrap_or_else(|| panic!("{key} is not listed"));
        assert_eq!(item["class"], "never", "{key}");
        assert_eq!(item["kind"], "list", "{key}");
        let refused = r
            .call(
                &agent(),
                ops::SETTINGS_SET,
                json!({"key": key, "value": ["a"]}),
            )
            .unwrap_err();
        assert_eq!(
            refused.code,
            notchling_local_api::ErrorCode::Forbidden,
            "{key}"
        );
        assert_eq!(stored(&r, key), None, "{key}");
    }
}

fn app_caller() -> Caller {
    crate::acting_ops_tests::app()
}
