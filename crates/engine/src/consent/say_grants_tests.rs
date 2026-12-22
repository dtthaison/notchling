use super::{say_window, ConsentStore, SayGrant, HOUR_MS};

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
