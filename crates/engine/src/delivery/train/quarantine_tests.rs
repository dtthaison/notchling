use super::quarantine::{
    add, describe, expired, is_quarantined, parse, remove, render, Entry, New, Refusal, MAX_BYTES,
    MAX_ENTRIES,
};
use super::support::NOW;
use crate::delivery::config::Quarantine;
use crate::delivery::date::{ymd, DAY};

fn limits() -> Quarantine {
    Quarantine::default()
}

fn urls() -> Vec<String> {
    vec!["https://x.test/run/1".into(), "https://x.test/run/2".into()]
}

fn new(test: &str) -> New {
    New {
        test: test.into(),
        check: "unit".into(),
        os: None,
        issue: 7,
        evidence: urls(),
    }
}

fn entry(test: &str, os: Option<&str>, expires: String) -> Entry {
    Entry {
        test: test.into(),
        check: "unit".into(),
        os: os.map(String::from),
        issue: 7,
        added: ymd(NOW - 5 * DAY),
        expires,
        evidence: urls(),
    }
}

#[test]
fn empty_text_is_an_empty_list() {
    assert_eq!(parse(""), Ok(Vec::new()));
    assert_eq!(parse("  \n\t"), Ok(Vec::new()));
}

#[test]
fn text_that_is_not_a_list_is_unreadable() {
    assert!(matches!(parse("{"), Err(Refusal::Unreadable(_))));
    assert!(matches!(parse("{\"a\":1}"), Err(Refusal::Unreadable(_))));
    assert!(matches!(
        parse("[{\"test\":1}]"),
        Err(Refusal::Unreadable(_))
    ));
}

#[test]
fn a_file_over_64_kib_is_too_large() {
    let text = " ".repeat(MAX_BYTES + 1);
    assert_eq!(parse(&text), Err(Refusal::TooLarge));
}

#[test]
fn render_sorts_and_parse_reads_it_back() {
    let later = entry("zeta", None, ymd(NOW + DAY));
    let mac = entry("alpha", Some("macos"), ymd(NOW + DAY));
    let any = entry("alpha", None, ymd(NOW + DAY));
    let text = render(&[later.clone(), mac.clone(), any.clone()]);
    assert!(text.ends_with("]\n"));
    assert!(text.contains("\n  {\n    \"test\": \"alpha\""));
    let back = parse(&text).expect("parse");
    assert_eq!(back, vec![any, mac, later]);
}

#[test]
fn the_os_is_left_out_when_there_is_none() {
    let none = render(&[entry("a", None, ymd(NOW + DAY))]);
    assert!(!none.contains("\"os\""));
    let some = render(&[entry("a", Some("linux"), ymd(NOW + DAY))]);
    assert!(some.contains("\"os\": \"linux\""));
}

#[test]
fn an_empty_list_renders_as_an_empty_array() {
    assert_eq!(render(&[]), "[]\n");
}

#[test]
fn an_add_stamps_the_dates() {
    let out = add(&[], new("t1"), NOW, &limits()).expect("add");
    assert_eq!(out.len(), 1);
    assert_eq!(out[0].added, ymd(NOW));
    assert_eq!(out[0].expires, ymd(NOW + 14 * DAY));
    assert_eq!(out[0].issue, 7);
    assert_eq!(out[0].evidence, urls());
}

#[test]
fn the_days_come_from_the_config() {
    let cfg = Quarantine {
        days: 3,
        ..Quarantine::default()
    };
    let out = add(&[], new("t1"), NOW, &cfg).expect("add");
    assert_eq!(out[0].expires, ymd(NOW + 3 * DAY));
}

#[test]
fn an_add_needs_an_issue() {
    let mut n = new("t1");
    n.issue = 0;
    assert_eq!(add(&[], n, NOW, &limits()), Err(Refusal::NoIssue));
}

#[test]
fn an_add_needs_two_distinct_https_attempts() {
    let cases: Vec<Vec<String>> = vec![
        vec![],
        vec!["https://x.test/1".into()],
        vec!["https://x.test/1".into(), "https://x.test/1".into()],
        vec!["https://x.test/1".into(), "http://x.test/2".into()],
        vec!["https://x.test/1".into(), "".into()],
        vec!["https://x.test/1".into(), "https://".into()],
        vec!["https://x.test/1".into(), "https://x.test/2 3".into()],
    ];
    for evidence in cases {
        let mut n = new("t1");
        n.evidence = evidence.clone();
        assert_eq!(
            add(&[], n, NOW, &limits()),
            Err(Refusal::NeedsTwoAttempts),
            "{evidence:?}"
        );
    }
}

#[test]
fn extra_evidence_is_kept_once() {
    let mut n = new("t1");
    n.evidence = vec![
        "https://x.test/1".into(),
        "https://x.test/1".into(),
        "https://x.test/2".into(),
        "https://x.test/3".into(),
    ];
    let out = add(&[], n, NOW, &limits()).expect("add");
    assert_eq!(out[0].evidence.len(), 3);
}

#[test]
fn bad_fields_are_refused() {
    let mut n = new("");
    assert_eq!(
        add(&[], n.clone(), NOW, &limits()),
        Err(Refusal::BadField("test"))
    );
    n.test = "x".repeat(300);
    assert_eq!(
        add(&[], n.clone(), NOW, &limits()),
        Err(Refusal::BadField("test"))
    );
    n.test = "line\nbreak".into();
    assert_eq!(
        add(&[], n.clone(), NOW, &limits()),
        Err(Refusal::BadField("test"))
    );
    n.test = "x".repeat(299);
    assert!(add(&[], n.clone(), NOW, &limits()).is_ok());
    n.check = String::new();
    assert_eq!(
        add(&[], n.clone(), NOW, &limits()),
        Err(Refusal::BadField("check"))
    );
    n.check = "unit".into();
    n.os = Some(String::new());
    assert_eq!(add(&[], n, NOW, &limits()), Err(Refusal::BadField("os")));
}

#[test]
fn the_same_test_twice_is_a_duplicate() {
    let first = add(&[], new("t1"), NOW, &limits()).expect("add");
    assert_eq!(
        add(&first, new("t1"), NOW + DAY, &limits()),
        Err(Refusal::Duplicate)
    );
}

#[test]
fn another_os_or_check_is_not_a_duplicate() {
    let first = add(&[], new("t1"), NOW, &limits()).expect("add");
    let mut mac = new("t1");
    mac.os = Some("macos".into());
    let both = add(&first, mac, NOW, &limits()).expect("add");
    assert_eq!(both.len(), 2);
    let mut other = new("t1");
    other.check = "lint".into();
    assert_eq!(add(&both, other, NOW, &limits()).expect("add").len(), 3);
}

#[test]
fn an_expired_duplicate_is_replaced() {
    let old = entry("t1", None, ymd(NOW - DAY));
    let out = add(&[old], new("t1"), NOW, &limits()).expect("add");
    assert_eq!(out.len(), 1);
    assert_eq!(out[0].expires, ymd(NOW + 14 * DAY));
}

#[test]
fn the_list_is_capped() {
    let cfg = Quarantine {
        max: 2,
        ..Quarantine::default()
    };
    let one = add(&[], new("a"), NOW, &cfg).expect("add");
    let two = add(&one, new("b"), NOW, &cfg).expect("add");
    assert_eq!(add(&two, new("c"), NOW, &cfg), Err(Refusal::Cap(2)));
}

#[test]
fn replacing_an_expired_entry_does_not_hit_the_cap() {
    let cfg = Quarantine {
        max: 1,
        ..Quarantine::default()
    };
    let old = entry("a", None, ymd(NOW - DAY));
    assert!(add(&[old], new("a"), NOW, &cfg).is_ok());
}

#[test]
fn the_result_of_an_add_is_sorted() {
    let first = add(&[], new("b"), NOW, &limits()).expect("add");
    let second = add(&first, new("a"), NOW, &limits()).expect("add");
    let tests: Vec<&str> = second.iter().map(|e| e.test.as_str()).collect();
    assert_eq!(tests, vec!["a", "b"]);
}

#[test]
fn expiry_is_reached_on_the_day() {
    let yesterday = entry("a", None, ymd(NOW - DAY));
    let today = entry("b", None, ymd(NOW));
    let tomorrow = entry("c", None, ymd(NOW + DAY));
    let list = [yesterday, today, tomorrow];
    let found = expired(&list, NOW);
    let gone: Vec<&str> = found.iter().map(|e| e.test.as_str()).collect();
    assert_eq!(gone, vec!["a", "b"]);
    assert_eq!(expired(&list, NOW - 2 * DAY).len(), 0);
}

#[test]
fn a_bad_expiry_counts_as_expired() {
    for text in [
        "soon",
        "",
        "2026-13-01",
        "2026-12-32",
        "2026-1-01",
        "2026/12/01",
    ] {
        let list = [entry("a", None, text.to_string())];
        assert_eq!(expired(&list, NOW).len(), 1, "{text}");
        assert!(!is_quarantined(&list, "a", "unit", None, NOW), "{text}");
    }
}

#[test]
fn a_live_entry_quarantines_its_test() {
    let list = [entry("a", None, ymd(NOW + DAY))];
    assert!(is_quarantined(&list, "a", "unit", None, NOW));
    assert!(is_quarantined(&list, "a", "unit", Some("linux"), NOW));
    assert!(!is_quarantined(&list, "b", "unit", None, NOW));
    assert!(!is_quarantined(&list, "a", "lint", None, NOW));
}

#[test]
fn an_entry_for_one_os_only_covers_that_os() {
    let list = [entry("a", Some("macos"), ymd(NOW + DAY))];
    assert!(is_quarantined(&list, "a", "unit", Some("macos"), NOW));
    assert!(!is_quarantined(&list, "a", "unit", Some("linux"), NOW));
    assert!(!is_quarantined(&list, "a", "unit", None, NOW));
}

#[test]
fn an_expired_entry_quarantines_nothing() {
    let list = [entry("a", None, ymd(NOW))];
    assert!(!is_quarantined(&list, "a", "unit", None, NOW));
    assert!(is_quarantined(&list, "a", "unit", None, NOW - DAY));
}

#[test]
fn remove_drops_the_named_tests() {
    let list = [
        entry("a", None, ymd(NOW + DAY)),
        entry("b", None, ymd(NOW + DAY)),
        entry("c", Some("linux"), ymd(NOW + DAY)),
    ];
    let left = remove(&list, &["a".to_string(), "c".to_string()]);
    assert_eq!(left.len(), 1);
    assert_eq!(left[0].test, "b");
    assert_eq!(remove(&list, &[]).len(), 3);
}

fn one_json(tweak: impl Fn(&mut serde_json::Value)) -> String {
    let mut value = serde_json::to_value(entry("a", None, ymd(NOW + DAY))).expect("value");
    tweak(&mut value);
    serde_json::to_string(&[value]).expect("text")
}

#[test]
fn a_key_nobody_knows_is_refused() {
    let text = one_json(|v| v["reason"] = "slow".into());
    assert!(matches!(parse(&text), Err(Refusal::Unreadable(_))));
}

#[test]
fn an_entry_that_is_not_shaped_right_is_refused() {
    let cases: [(&str, serde_json::Value, Refusal); 6] = [
        ("test", "".into(), Refusal::BadField("test")),
        ("check", "a\nb".into(), Refusal::BadField("check")),
        ("issue", 0.into(), Refusal::NoIssue),
        ("added", "2026-13-01".into(), Refusal::BadField("added")),
        ("expires", "soon".into(), Refusal::BadField("expires")),
        (
            "evidence",
            vec!["http://x.test/1"].into(),
            Refusal::BadField("evidence"),
        ),
    ];
    for (key, value, refusal) in cases {
        let text = one_json(|v| v[key] = value.clone());
        assert_eq!(parse(&text), Err(refusal), "{key}");
    }
}

#[test]
fn a_list_over_the_entry_cap_is_too_large() {
    let one = serde_json::to_value(entry("a", None, ymd(NOW + DAY))).expect("value");
    let text = serde_json::to_string(&vec![one; MAX_ENTRIES + 1]).expect("text");
    assert_eq!(parse(&text), Err(Refusal::TooLarge));
}

#[test]
fn every_refusal_has_words() {
    let all = [
        Refusal::Unreadable("x".into()),
        Refusal::TooLarge,
        Refusal::Cap(3),
        Refusal::Duplicate,
        Refusal::NoIssue,
        Refusal::NeedsTwoAttempts,
        Refusal::BadField("test"),
    ];
    for refusal in &all {
        assert!(describe(refusal).len() > 10);
    }
}
