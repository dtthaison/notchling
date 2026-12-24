use crate::providers_ops_tests::{codex_login, Rig};
use notchling_engine::accounts::procs::{FakeApps, FakeProcs};
use notchling_local_api::ops;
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
