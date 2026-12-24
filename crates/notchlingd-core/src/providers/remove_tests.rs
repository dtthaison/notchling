use crate::providers_ops_tests::{codex_login, no_secrets, Rig};
use notchling_engine::accounts::procs::{FakeApps, FakeProcs};
use notchling_local_api::{ops, ErrorCode};
use serde_json::{json, Value};

const CODEX_SAVED: &str = "Notchling Codex";

fn listed(rig: &Rig, provider: &str) -> Vec<String> {
    let list = rig
        .call(ops::PROVIDERS_LIST, json!({"sync": false}))
        .unwrap();
    list["providers"]
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["id"] == provider)
        .unwrap()["state"]["accounts"]
        .as_array()
        .unwrap()
        .iter()
        .map(|a| a["id"].as_str().unwrap().to_string())
        .collect()
}

#[test]
fn a_login_that_stays_in_the_keychain_is_never_said_to_be_removed() {
    let rig = Rig::new("remove-fails", true, FakeProcs::new(), FakeApps::new());
    std::fs::write(rig.codex_auth(), codex_login("a@example.com", "u1", "w1")).unwrap();
    rig.call(ops::PROVIDERS_LIST, json!({})).unwrap();
    assert_eq!(listed(&rig, "codex"), ["u1:w1"]);
    std::fs::remove_file(rig.codex_auth()).unwrap();
    rig.call(ops::PROVIDERS_LIST, json!({})).unwrap();

    rig.keychain.fail_deletes(true);
    let args = json!({"provider": "codex", "id": "u1:w1"});
    let refused = rig.call(ops::PROVIDERS_REMOVE, args.clone()).unwrap_err();
    assert_eq!(refused.code, ErrorCode::Failed);
    assert!(
        refused.message.contains("still listed"),
        "{}",
        refused.message
    );
    assert!(!refused.message.contains("u1:w1"), "{}", refused.message);
    assert_eq!(listed(&rig, "codex"), ["u1:w1"]);
    assert!(rig.keychain.get(CODEX_SAVED, "u1:w1").is_some());
    let event = rig.wait_for(|e| e["reason"] == "removeFailed");
    assert_eq!(event["state"], "failed");
    assert_eq!(event["error"], refused.message.as_str());
    no_secrets(&event);
    assert!(!rig.events().iter().any(|e| e["reason"] == "remove"));

    rig.keychain.fail_deletes(false);
    let reply = rig.call(ops::PROVIDERS_REMOVE, args).unwrap();
    assert_eq!(reply, json!({"removed": true}));
    assert_eq!(listed(&rig, "codex"), Vec::<String>::new());
    assert_eq!(rig.keychain.get(CODEX_SAVED, "u1:w1"), None);
    let event: Value = rig.wait_for(|e| e["reason"] == "remove");
    assert_eq!(event["state"], "done");
    assert_eq!(event["id"], "u1:w1");
}
