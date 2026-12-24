use crate::providers_ops_tests::{codex_login, no_secrets, Rig};
use notchling_engine::accounts::procs::{FakeApps, FakeProcs};
use notchling_engine::providers::HttpResponse;
use notchling_local_api::ops;
use serde_json::{json, Value};

fn usage(rig: &Rig) -> Value {
    rig.call(
        ops::PROVIDERS_USAGE,
        json!({"provider": "codex", "refresh": true}),
    )
    .unwrap()
}

fn answered(status: u16, body: &str) -> Result<HttpResponse, String> {
    Ok(HttpResponse {
        status,
        body: body.as_bytes().to_vec(),
    })
}

fn expired_login() -> Vec<u8> {
    let login = String::from_utf8(codex_login("a@example.com", "u1", "w1")).unwrap();
    let mut login: Value = serde_json::from_str(&login).unwrap();
    login["tokens"]["access_token"] = json!("eyJhbGciOiJSUzI1NiJ9.eyJleHAiOjF9.sig");
    login.to_string().into_bytes()
}

#[test]
fn a_limits_read_that_fails_says_why_until_one_works() {
    let rig = Rig::new("limits-note", true, FakeProcs::new(), FakeApps::new());
    std::fs::write(rig.codex_auth(), codex_login("a@example.com", "u1", "w1")).unwrap();
    for (answer, words) in [
        (answered(401, "SECRET-BODY"), "refused"),
        (answered(500, "SECRET-BODY"), "no answer"),
        (Err("SECRET-BODY".to_string()), "no answer"),
        (answered(200, "SECRET-BODY"), "couldn't be read"),
    ] {
        rig.http.push(answer);
        let reply = usage(&rig);
        let why = reply["errors"]["u1:w1"].as_str().unwrap_or_default();
        assert!(why.to_lowercase().contains(words), "{words}: {reply}");
        assert!(!reply.to_string().contains("SECRET-BODY"), "{reply}");
        no_secrets(&reply);
    }
    rig.http.push(answered(
        200,
        r#"{"plan_type":"plus","rate_limit":{"primary_window":{"used_percent":12,"limit_window_seconds":18000,"reset_at":2000000}}}"#,
    ));
    let reply = usage(&rig);
    assert!(reply.get("errors").is_none(), "{reply}");
    assert!(reply["reports"]["u1:w1"].is_object(), "{reply}");
}

#[test]
fn an_expired_token_sends_no_request_and_says_how_to_renew_it() {
    let rig = Rig::new("limits-expired", true, FakeProcs::new(), FakeApps::new());
    std::fs::write(rig.codex_auth(), expired_login()).unwrap();
    let reply = usage(&rig);
    let why = reply["errors"]["u1:w1"].as_str().unwrap_or_default();
    assert!(why.contains("Use this account once in Codex"), "{reply}");
    assert_eq!(rig.http.calls(), 0);
    no_secrets(&reply);
}

const USAGE: &str = r#"{"plan_type":"plus","rate_limit":{"primary_window":{"used_percent":12,"limit_window_seconds":18000,"reset_at":2000000}}}"#;

fn spare_and_in_use(tag: &str, spare: Vec<u8>) -> Rig {
    let rig = Rig::new(tag, true, FakeProcs::new(), FakeApps::new());
    for login in [spare, codex_login("b@example.com", "u2", "w2")] {
        std::fs::write(rig.codex_auth(), login).unwrap();
        rig.call(ops::PROVIDERS_LIST, json!({})).unwrap();
    }
    rig
}

#[test]
fn a_spare_account_whose_token_ran_out_is_told_calmly_to_use_it_once() {
    let rig = spare_and_in_use("limits-spare-expired", expired_login());
    rig.http.push(answered(200, USAGE));
    let reply = usage(&rig);
    let why = reply["errors"]["u1:w1"].as_str().unwrap_or_default();
    assert!(why.contains("Use this account once in Codex"), "{reply}");
    for word in ["sign in", "signed out", "expired"] {
        assert!(!why.to_lowercase().contains(word), "{word}: {why}");
    }
    assert_eq!(reply["calm"], json!(["u1:w1"]), "{reply}");
    no_secrets(&reply);
}

#[test]
fn a_signed_out_login_is_not_called_expired() {
    let mut login: Value =
        serde_json::from_slice(&codex_login("a@example.com", "u1", "w1")).unwrap();
    login["tokens"]
        .as_object_mut()
        .unwrap()
        .remove("access_token");
    let rig = spare_and_in_use("limits-signed-out", login.to_string().into_bytes());
    rig.http.push(answered(200, USAGE));
    let reply = usage(&rig);
    let why = reply["errors"]["u1:w1"].as_str().unwrap_or_default();
    assert!(why.contains("sign in again"), "{reply}");
    assert!(!why.to_lowercase().contains("expired"), "{reply}");
    assert!(reply.get("calm").is_none(), "{reply}");
    no_secrets(&reply);
}

#[test]
fn a_keychain_that_cannot_be_read_is_the_reason_the_row_shows() {
    let spare = codex_login("a@example.com", "u1", "w1");
    let rig = spare_and_in_use("limits-unread", spare);
    rig.http.push(answered(401, ""));
    rig.http.push(answered(200, USAGE));
    let reply = usage(&rig);
    let why = reply["errors"]["u1:w1"].as_str().unwrap_or_default();
    assert!(why.contains("refused"), "{reply}");

    rig.keychain.fail_reads(true);
    rig.http.push(answered(200, USAGE));
    let reply = usage(&rig);
    let why = reply["errors"]["u1:w1"].as_str().unwrap_or_default();
    assert!(why.contains("Keychain"), "{reply}");
    assert!(!why.contains("refused"), "{reply}");
    assert!(reply.get("calm").is_none(), "{reply}");

    rig.keychain.fail_reads(false);
    rig.http.push(answered(200, USAGE));
    rig.http.push(answered(200, USAGE));
    let reply = usage(&rig);
    assert!(reply.get("errors").is_none(), "{reply}");
}
