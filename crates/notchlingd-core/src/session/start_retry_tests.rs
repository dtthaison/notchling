use super::*;

fn state_after_yes(r: &Rig, id: &str) -> String {
    let _ = r.consent.decide(id, true, None, "mac", None);
    let row = r.consent.wait_for(id, Duration::from_secs(5)).unwrap();
    row.state.as_str().to_string()
}

fn by_default(key: &str) -> Value {
    let mut asked = with(ToolId::Notchling, "consent", json!({"key": key}));
    asked["endpoint"] = Value::Null;
    asked
}

fn set_defaults(r: &Rig, endpoint: Option<&str>, mode: Option<&str>) {
    *r.dir.defaults.lock().unwrap() = Defaults::of(endpoint, mode);
}

#[test]
fn a_retry_that_words_its_reason_differently_finds_its_request() {
    for c in cases() {
        let word = c.tool.name();
        let r = rig(&format!("retry-reason-{word}"));
        let first = json!({"key": "k1", "reason": "Review the diff"});
        let reply = r.call(ops::SESSION_START, with(c.tool, "consent", first));
        let id = r.card_of(&reply.unwrap());
        let other = json!({"key": "k1", "reason": "Look at the diff"});
        let bare = json!({"key": "k1"});
        for consent in [other, bare.clone()] {
            let again = r.call(ops::SESSION_START, with(c.tool, "consent", consent));
            assert_eq!(again.unwrap()["request"]["id"], json!(id), "{word}");
            assert_eq!(r.cards(), 1, "{word}");
        }
        assert_eq!(r.allow(&id, "mac").state.as_str(), "applied", "{word}");
        let after = r.call(ops::SESSION_START, with(c.tool, "consent", bare));
        let done = &after.unwrap()["request"]["result"]["session"];
        assert_eq!(done, c.session, "{word}");
        assert_eq!(begun(&r).len(), 1, "{word}");
    }
}

#[test]
fn a_changed_default_never_makes_a_retry_a_new_request() {
    let r = rig("retry-default");
    set_defaults(&r, Some("gpu"), Some("edits"));
    let id = r.card_of(&r.call(ops::SESSION_START, by_default("k1")).unwrap());
    set_defaults(&r, Some("gpu"), Some("plan"));
    let again = r.call(ops::SESSION_START, by_default("k1")).unwrap();
    assert_eq!(again["request"]["id"], json!(id));
    set_defaults(&r, Some("gpu"), Some("edits"));
    assert_eq!(state_after_yes(&r, &id), "applied");
    set_defaults(&r, Some("gpu"), None);
    let after = r.call(ops::SESSION_START, by_default("k1")).unwrap();
    assert_eq!(after["request"]["id"], json!(id));
    assert_eq!(begun(&r).len(), 1);
}

#[test]
fn a_default_that_changed_since_the_card_withdraws_the_start() {
    for (word, endpoint, mode) in [
        ("mode", Some("gpu"), Some("auto")),
        ("no mode", Some("gpu"), None),
        ("endpoint", Some("other"), Some("edits")),
        ("no endpoint", None, Some("edits")),
    ] {
        let r = rig("retry-default-moved");
        set_defaults(&r, Some("gpu"), Some("edits"));
        let id = r.card_of(&r.call(ops::SESSION_START, by_default("k1")).unwrap());
        set_defaults(&r, endpoint, mode);
        assert_eq!(state_after_yes(&r, &id), "withdrawn", "{word}");
        assert!(begun(&r).is_empty(), "{word}");
    }
}

#[test]
fn a_changed_default_leaves_a_start_that_named_its_own_parts_alone() {
    let r = rig("retry-default-named");
    set_defaults(&r, Some("gpu"), Some("edits"));
    let mut named = by_default("k1");
    named["endpoint"] = json!("gpu");
    named["mode"] = json!("edits");
    let id = r.card_of(&r.call(ops::SESSION_START, named).unwrap());
    set_defaults(&r, Some("other"), Some("auto"));
    assert_eq!(state_after_yes(&r, &id), "applied");
    assert_eq!(begun(&r)[0].1["mode"], "edits");
}
