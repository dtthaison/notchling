use super::*;
use notchling_engine::accounts::claude::signin::SignIn;
use serde_json::Value;

const ID3: &str = "a3a3:0303";

fn row(id: &str, email: &str, lane: Option<&str>) -> Value {
    json!({"id": id, "email": email, "plan": "Pro", "needsLogin": false, "lane": lane})
}

fn call(w: &World, op: &str, args: Value) -> Value {
    w.ops.call(&app(), op, &args).unwrap()
}

fn last_event(w: &World) -> Value {
    w.room.named("accounts.changed").pop().unwrap()
}

#[test]
fn the_account_replies_and_their_event_are_as_on_the_wire_today() {
    let chain = Arc::new(MemoryKeychain::new());
    let http = Arc::new(ScriptedHttp::new());
    let w = world("wire", true, chain.clone(), http.clone());
    std::fs::write(
        w.d.0.join("home/.claude.json"),
        "{\"oauthAccount\": {\"accountUuid\": \"a1a1\", \"organizationUuid\": \"0101\", \"emailAddress\": \"one@example.com\"}}",
    )
    .unwrap();
    chain.put(
        LIVE_SERVICE,
        "me",
        r#"{"claudeAiOauth":{"accessToken":"test-access-1"}}"#,
    );
    let saved = slot(ID2, "two@example.com", "2").replace(
        r#""claudeAiOauth":{"#,
        r#""claudeAiOauth":{"subscriptionType":"pro","#,
    );
    chain.put(SAVED_SERVICE, ID2, &saved);
    std::fs::create_dir_all(w.d.0.join("data/daemon")).unwrap();
    std::fs::write(
        w.d.0.join("data/daemon/accounts.json"),
        format!(
            r#"[{{"id":"{ID1}","email":"one@example.com","plan":"Pro"}},{{"id":"{ID2}","email":"two@example.com","plan":"Pro"}}]"#
        ),
    )
    .unwrap();
    http.answer(PROFILE_URL, 200, &profile(ID1, "one@example.com"));

    let switched = json!({"on": true, "active": ID2, "accounts": [
        row(ID1, "one@example.com", None),
        row(ID2, "two@example.com", None),
    ]});
    assert_eq!(call(&w, ops::ACCOUNTS_SWITCH, json!({"id": ID2})), switched);
    let mut event = switched;
    event["lanes"] = json!([]);
    assert_eq!(last_event(&w), event);

    call(&w, ops::LANES_CREATE, json!({"account": ID1}));
    let path = w.d.0.join("home/.claude-lanes/one").display().to_string();
    let lanes = json!([{
        "name": "one",
        "path": path,
        "accountID": ID1,
        "email": "one@example.com",
        "folder": null,
        "startCommand": format!("CLAUDE_CONFIG_DIR='{path}' claude"),
    }]);
    let listed = json!({"on": true, "active": ID2, "accounts": [
        row(ID1, "one@example.com", Some("one")),
        row(ID2, "two@example.com", None),
    ]});
    assert_eq!(call(&w, ops::ACCOUNTS_LIST, json!({})), listed);
    assert_eq!(
        call(&w, ops::LANES_LIST, json!({})),
        json!({"lanes": lanes})
    );

    http.answer(
        TOKEN_URL,
        200,
        r#"{"access_token":"test-access-3","refresh_token":"test-refresh-3","expires_in":3600}"#,
    );
    http.answer(PROFILE_URL, 200, &profile(ID3, "three@example.com"));
    let begun = call(&w, ops::ACCOUNTS_ADD_BEGIN, json!({}));
    let url = begun["url"].as_str().unwrap().to_string();
    let port: u16 = url
        .split("localhost%3A")
        .nth(1)
        .unwrap()
        .split('%')
        .next()
        .unwrap()
        .parse()
        .unwrap();
    assert_eq!(
        begun,
        json!({"login": "signin-1", "url": SignIn::new([7u8; 64], port).page_url()})
    );
    let finish = json!({"login": "signin-1"});
    assert_eq!(
        call(&w, ops::ACCOUNTS_ADD_FINISH, finish.clone()),
        json!({"login": "signin-1", "state": "waiting"})
    );
    get(
        port,
        &format!("/callback?code=test-code&state={}", state_of(&url)),
    );
    assert_eq!(
        call(&w, ops::ACCOUNTS_ADD_FINISH, finish),
        json!({"login": "signin-1", "state": "added", "account":
            {"id": ID3, "email": "three@example.com", "plan": "Pro", "needsLogin": false}})
    );
    let mut added = listed.clone();
    added["accounts"]
        .as_array_mut()
        .unwrap()
        .push(row(ID3, "three@example.com", None));
    added["lanes"] = lanes.clone();
    assert_eq!(last_event(&w), added);

    assert_eq!(call(&w, ops::ACCOUNTS_REMOVE, json!({"id": ID3})), listed);
    let mut removed = listed;
    removed["lanes"] = lanes;
    assert_eq!(last_event(&w), removed);
}
