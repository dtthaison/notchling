use crate::providers_ops_tests::{codex_login, Rig};
use notchling_engine::accounts::procs::{FakeApps, FakeProcs};
use notchling_local_api::{ops, ErrorCode};
use serde_json::{json, Value};

fn provider(id: &str, title: &str, capabilities: &[&str], available: bool, state: Value) -> Value {
    json!({
        "id": id,
        "title": title,
        "capabilities": capabilities,
        "available": available,
        "state": state,
    })
}

fn state(accounts: Value, active: Option<&str>, unlisted: Option<&str>) -> Value {
    json!({
        "accounts": accounts,
        "active_id": active,
        "busy": false,
        "adding": false,
        "sign_in_url": null,
        "unlisted_active_title": unlisted,
    })
}

#[test]
fn providers_list_is_as_on_the_wire_today_and_claude_code_is_not_in_it() {
    let rig = Rig::new("wire", true, FakeProcs::new(), FakeApps::new());
    std::fs::write(rig.codex_auth(), codex_login("a@example.com", "u1", "w1")).unwrap();
    let codex = json!([{"id": "u1:w1", "email": "a@example.com", "plan": null,
        "needs_login": false, "switchable": true}]);
    assert_eq!(
        rig.call(ops::PROVIDERS_LIST, json!({})).unwrap(),
        json!({"accounts_on": true, "providers": [
            provider("claudeDesktop", "Claude Desktop", &["addAccount", "restartsApp"], false,
                state(json!([]), None, Some("Signed in"))),
            provider("codex", "Codex", &["addAccount", "usage", "autoSwitch"], true,
                state(codex, Some("u1:w1"), None)),
            provider("antigravity", "Antigravity",
                &["addAccount", "restartsApp", "usage", "refreshInactive"], false,
                state(json!([]), None, None)),
        ]})
    );
}

#[test]
fn with_accounts_off_the_list_is_masked_as_today() {
    let rig = Rig::new("wire-off", false, FakeProcs::new(), FakeApps::new());
    let masked = |id: &str, title: &str, capabilities: &[&str], unlisted: Option<&str>| {
        let mut listed = provider(
            id,
            title,
            capabilities,
            true,
            state(json!([]), None, unlisted),
        );
        listed["available"] = Value::Null;
        listed
    };
    assert_eq!(
        rig.call(ops::PROVIDERS_LIST, json!({})).unwrap(),
        json!({"accounts_on": false, "providers": [
            masked("claudeDesktop", "Claude Desktop", &["addAccount", "restartsApp"],
                Some("Signed in")),
            masked("codex", "Codex", &["addAccount", "usage", "autoSwitch"], None),
            masked("antigravity", "Antigravity",
                &["addAccount", "restartsApp", "usage", "refreshInactive"], None),
        ]})
    );
    assert!(rig.events().is_empty());
}

#[test]
fn claude_code_is_no_provider_to_any_providers_op() {
    let rig = Rig::new("wire-claude", true, FakeProcs::new(), FakeApps::new());
    for op in [
        ops::PROVIDERS_SWITCH,
        ops::PROVIDERS_ADD_BEGIN,
        ops::PROVIDERS_ADD_CANCEL,
        ops::PROVIDERS_REMOVE,
        ops::PROVIDERS_USAGE,
        ops::PROVIDERS_REFRESH,
    ] {
        let e = rig
            .call(op, json!({"provider": "claudeCode", "id": "a1a1:0101"}))
            .unwrap_err();
        assert_eq!(
            (e.code, e.message.as_str()),
            (ErrorCode::BadRequest, "no provider named claudeCode"),
            "{op}"
        );
    }
    assert!(rig.events().is_empty());
}

#[test]
fn a_list_that_syncs_sends_one_event_as_today() {
    let rig = Rig::new("wire-event", true, FakeProcs::new(), FakeApps::new());
    rig.call(ops::PROVIDERS_LIST, json!({})).unwrap();
    assert_eq!(
        rig.events(),
        vec![json!({"provider": null, "reason": "sync"})]
    );
}
