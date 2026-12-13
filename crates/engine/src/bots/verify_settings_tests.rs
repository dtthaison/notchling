use crate::bots::store::BotStore;
use crate::bots::verify_settings::*;

#[test]
fn a_project_with_nothing_saved_asks_on_the_mac_with_the_default_caps() {
    let s = BotStore::in_memory_for_tests();
    let got = s.verify_settings("p").unwrap();
    assert_eq!(got, VerifySettings::default());
    assert_eq!(got.post, Post::Ask);
    assert_eq!(got.reproduce_on, MAC);
    assert!(!got.auto_queue);
    assert_eq!(got.cap("verdicts"), 20);
    assert_eq!(got.cap("reproductions"), 10);
    assert_eq!(got.cap("comments"), 20);
    assert_eq!(got.cap("status"), 30);
    assert_eq!(got.cap("labels"), 3);
    assert_eq!(got.cap("cards"), 10);
    assert_eq!(got.cap("rechecks"), 3);
    assert_eq!(got.all_caps().len(), CAP_KINDS.len());
}

#[test]
fn settings_are_kept_per_project_and_bad_saved_json_reads_as_default() {
    let s = BotStore::in_memory_for_tests();
    let mut next = VerifySettings {
        post: Post::Auto,
        reproduce_on: "m1".into(),
        ..VerifySettings::default()
    };
    next.caps.insert("verdicts".into(), 5);
    s.put_verify_settings("p", &next).unwrap();
    assert_eq!(s.verify_settings("p").unwrap(), next);
    assert_eq!(s.verify_settings("q").unwrap(), VerifySettings::default());
    let broken = VerifySettings {
        reproduce_on: "no spaces allowed".into(),
        ..VerifySettings::default()
    };
    s.put_verify_settings("p", &broken).unwrap();
    assert_eq!(s.verify_settings("p").unwrap(), VerifySettings::default());
}

#[test]
fn checks_refuse_unknown_caps_huge_caps_bad_machines_and_bad_logins() {
    let mut s = VerifySettings::default();
    assert!(s.check().is_ok());
    s.caps.insert("everything".into(), 1);
    assert_eq!(s.check(), Err(SettingsError::CapKind("everything".into())));
    s.caps.clear();
    s.caps.insert("comments".into(), CAP_MAX + 1);
    assert_eq!(s.check(), Err(SettingsError::CapValue));
    s.caps.clear();
    s.reproduce_on = "../x".into();
    assert_eq!(s.check(), Err(SettingsError::Machine));
    s.reproduce_on = MAC.into();
    s.trusted = vec!["bad name".into()];
    assert_eq!(s.check(), Err(SettingsError::Trusted));
}

#[test]
fn narrower_means_less_posting_lower_caps_no_auto_queue_and_no_new_trusted_names() {
    let before = VerifySettings::default();
    let mut off = before.clone();
    off.post = Post::Off;
    assert!(off.narrower_than(&before));
    let mut auto = before.clone();
    auto.post = Post::Auto;
    assert!(!auto.narrower_than(&before));
    let mut lower = before.clone();
    lower.caps.insert("comments".into(), 1);
    assert!(lower.narrower_than(&before));
    let mut higher = before.clone();
    higher.caps.insert("comments".into(), 50);
    assert!(!higher.narrower_than(&before));
    let mut queue = before.clone();
    queue.auto_queue = true;
    assert!(!queue.narrower_than(&before));
    assert!(before.narrower_than(&queue));
    let mut machine = before.clone();
    machine.reproduce_on = "m1".into();
    assert!(!machine.narrower_than(&before));
    assert!(before.narrower_than(&machine));
    let mut friend = before.clone();
    friend.trusted = vec!["friend".into()];
    assert!(!friend.narrower_than(&before));
    assert!(before.narrower_than(&friend));
}

#[test]
fn the_watch_state_is_kept_per_repository_in_any_case() {
    let s = BotStore::in_memory_for_tests();
    assert_eq!(s.watch_state("O/R").unwrap(), None);
    s.put_watch_state("O/R", "{\"nextMs\":5}").unwrap();
    assert_eq!(
        s.watch_state("o/r").unwrap().as_deref(),
        Some("{\"nextMs\":5}")
    );
}

#[test]
fn post_words_parse_back() {
    for post in [Post::Auto, Post::Ask, Post::Off] {
        assert_eq!(Post::parse(post.as_str()), Some(post));
    }
    assert_eq!(Post::parse("always"), None);
}

#[test]
fn claim_and_quota_commit_together_or_neither_does() {
    let s = BotStore::in_memory_for_tests();
    let quota = Some(("verdicts:p", 1, 4));
    assert!(!s
        .save_watch("o/r", Some("stale"), "claimed", quota)
        .unwrap());
    assert_eq!(s.quota_used("verdicts:p", "verdicts", 4).unwrap(), 0);
    assert!(s.save_watch("o/r", None, "claimed", quota).unwrap());
    assert!(!s
        .save_watch("o/r", Some("claimed"), "second", quota)
        .unwrap());
    assert_eq!(s.watch_state("o/r").unwrap().as_deref(), Some("claimed"));
    assert_eq!(s.quota_used("verdicts:p", "verdicts", 4).unwrap(), 1);
}
