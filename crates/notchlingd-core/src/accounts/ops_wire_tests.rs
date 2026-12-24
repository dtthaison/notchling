use super::*;
use crate::acting_ops_tests::code;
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

fn lane_folder(w: &World, name: &str) -> String {
    let lanes = w.d.0.join("home").join(".claude-lanes");
    lanes.join(name).display().to_string()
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
    let path = lane_folder(&w, "one");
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
    assert_eq!(
        w.room.named("accounts.add.ended"),
        vec![json!({"login": "signin-1", "state": "added", "account":
            {"id": ID3, "email": "three@example.com", "plan": "Pro", "needsLogin": false}})]
    );

    assert_eq!(call(&w, ops::ACCOUNTS_REMOVE, json!({"id": ID3})), listed);
    let mut removed = listed;
    removed["lanes"] = lanes;
    assert_eq!(last_event(&w), removed);
}

fn refused(w: &World, op: &str, args: Value) -> (ErrorCode, String) {
    code(w.ops.call(&app(), op, &args))
}

#[test]
fn the_lane_replies_move_all_and_a_cancelled_sign_in_are_as_on_the_wire_today() {
    let chain = Arc::new(MemoryKeychain::new());
    let http = Arc::new(ScriptedHttp::new());
    let w = world("wire-lanes", true, chain.clone(), http.clone());
    std::fs::write(
        w.d.0.join("home/.claude.json"),
        "{\"oauthAccount\": {\"accountUuid\": \"a1a1\", \"organizationUuid\": \"0101\", \"emailAddress\": \"one@example.com\"}}",
    )
    .unwrap();
    chain.put(
        LIVE_SERVICE,
        "me",
        r#"{"claudeAiOauth":{"accessToken":"test-access-1","subscriptionType":"pro"}}"#,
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
    let rows = |active: &str, one: Option<&str>, two: Option<&str>| {
        json!({"on": true, "active": active, "accounts": [
            row(ID1, "one@example.com", one),
            row(ID2, "two@example.com", two),
        ]})
    };
    let with_lanes = |mut value: Value, lanes: Value| {
        value["lanes"] = lanes;
        value
    };

    assert_eq!(
        call(&w, ops::ACCOUNTS_LIST, json!({"sync": true})),
        rows(ID1, None, None)
    );
    assert_eq!(last_event(&w), with_lanes(rows(ID1, None, None), json!([])));

    let path = lane_folder(&w, "two");
    let lane = |account: &str, email: &str| {
        json!({
            "name": "two",
            "path": path,
            "accountID": account,
            "email": email,
            "folder": null,
            "startCommand": format!("CLAUDE_CONFIG_DIR='{path}' claude"),
        })
    };
    let two = lane(ID2, "two@example.com");
    assert_eq!(
        call(&w, ops::LANES_CREATE, json!({"account": ID2})),
        json!({"lane": two})
    );
    let in_lane = with_lanes(rows(ID1, None, Some("two")), json!([two]));
    assert_eq!(last_event(&w), in_lane);
    assert_eq!(
        call(
            &w,
            ops::LANES_SWITCH,
            json!({"name": "two", "account": ID2})
        ),
        json!({"lane": two})
    );
    assert_eq!(last_event(&w), in_lane);
    assert_eq!(
        refused(
            &w,
            ops::LANES_SWITCH,
            json!({"name": "two", "account": ID1})
        ),
        (
            ErrorCode::Failed,
            "That account is already in use in the main login or another lane.".into()
        )
    );
    assert_eq!(
        refused(&w, ops::ACCOUNTS_SWITCH, json!({"id": ID2, "plain": true})),
        (
            ErrorCode::Failed,
            "two@example.com is in use in the two lane. Switch or close that lane first.".into()
        )
    );
    assert_eq!(
        refused(&w, ops::ACCOUNTS_REMOVE, json!({"id": ID2})),
        (
            ErrorCode::Failed,
            "two@example.com is in use in the two lane. Close that lane first.".into()
        )
    );

    let one = lane(ID1, "one@example.com");
    let mut swapped = rows(ID2, Some("two"), None);
    swapped["laneMoved"] = json!({"lane": "two", "from": ID2, "to": ID1});
    swapped["lanes"] = json!([one]);
    assert_eq!(call(&w, ops::ACCOUNTS_SWITCH, json!({"id": ID2})), swapped);
    assert_eq!(
        last_event(&w),
        with_lanes(rows(ID2, Some("two"), None), json!([one]))
    );

    assert_eq!(
        call(&w, ops::LANES_REMOVE, json!({"name": "two"})),
        json!({"removed": true})
    );
    assert_eq!(last_event(&w), with_lanes(rows(ID2, None, None), json!([])));

    assert_eq!(
        refused(&w, ops::ACCOUNTS_RESULT, json!({"ticket": 99})),
        (
            ErrorCode::Failed,
            "No accounts job has that ticket (its result may have been read already).".into()
        )
    );

    let begun = call(&w, ops::ACCOUNTS_ADD_BEGIN, json!({}));
    let cancelled = json!({"login": "signin-1", "state": "cancelled"});
    assert_eq!(
        call(
            &w,
            ops::ACCOUNTS_ADD_FINISH,
            json!({"login": begun["login"], "cancel": true})
        ),
        cancelled
    );
    assert_eq!(w.room.named("accounts.add.ended"), vec![cancelled]);

    let lanes_file = w.d.0.join("data/lanes.json");
    let roots = Roots {
        main_dir: w.d.0.join("home/.claude"),
        lanes_file,
    };
    let acting = setup_in(true, PROMPT, sessions(), roots, None);
    w.ops.attach_acting(Arc::new(acting.ops));
    call(&w, ops::LANES_CREATE, json!({"account": ID1}));
    assert_eq!(
        call(
            &w,
            ops::ACCOUNTS_MOVE_ALL,
            json!({"target": ID1, "dryRun": true})
        ),
        json!({"plan": {"jobs": [], "closeLane": "one", "switchMain": ID1, "signedOut": []}})
    );
    assert_eq!(
        call(&w, ops::ACCOUNTS_MOVE_ALL, json!({"target": ID1})),
        json!({"closedLane": "one", "switchedTo": ID1, "moved": [], "errors": {}})
    );
    assert_eq!(last_event(&w), with_lanes(rows(ID1, None, None), json!([])));
}
