use super::*;
use crate::whatsnew::{Group, Kind};
use std::cmp::Ordering;

fn release(version: &str) -> Release {
    Release {
        version: version.to_string(),
        date: "2026-01-01".to_string(),
        groups: vec![Group {
            kind: Kind::Added,
            items: vec!["x".to_string()],
        }],
    }
}

fn releases() -> Vec<Release> {
    ["2.4.0", "2.3.0", "2.2.1", "2.0.0"]
        .iter()
        .map(|v| release(v))
        .collect()
}

#[test]
fn compare_orders_numbers_not_text() {
    assert_eq!(compare("2.4.0", "2.4.0"), Ordering::Equal);
    assert_eq!(compare("2.10.0", "2.9.0"), Ordering::Greater);
    assert_eq!(compare("2.4.0", "2.4.1"), Ordering::Less);
    assert_eq!(compare("3.0.0", "2.99.99"), Ordering::Greater);
}

#[test]
fn compare_ignores_a_leading_v_and_pads_short_versions() {
    assert_eq!(compare("v2.4.0", "2.4.0"), Ordering::Equal);
    assert_eq!(compare("V2.4.0", "v2.4.0"), Ordering::Equal);
    assert_eq!(compare("2.4", "2.4.0"), Ordering::Equal);
    assert_eq!(compare("2", "2.0.1"), Ordering::Less);
}

#[test]
fn compare_treats_non_numbers_as_zero() {
    assert_eq!(compare("x.y.z", "0.0.0"), Ordering::Equal);
    assert_eq!(compare("", "0.0.0"), Ordering::Equal);
    assert_eq!(compare("2.x.1", "2.0.1"), Ordering::Equal);
}

#[test]
fn a_pre_release_sorts_before_its_release() {
    assert_eq!(compare("2.5.0-beta.1", "2.5.0"), Ordering::Less);
    assert_eq!(compare("2.5.0", "2.5.0-beta.1"), Ordering::Greater);
    assert_eq!(compare("2.5.0-beta.2", "2.5.0-beta.10"), Ordering::Less);
    assert_eq!(compare("2.5.0-beta.1", "2.5.0-beta.1"), Ordering::Equal);
    assert_eq!(compare("2.5.0-alpha", "2.5.0-beta"), Ordering::Less);
    assert_eq!(compare("2.5.0-beta", "2.4.9"), Ordering::Greater);
    assert_eq!(compare("2.5.0+build7", "2.5.0"), Ordering::Equal);
}

#[test]
fn is_newer_is_strict() {
    assert!(is_newer("2.4.1", "2.4.0"));
    assert!(!is_newer("2.4.0", "2.4.0"));
    assert!(!is_newer("2.3.9", "2.4.0"));
}

#[test]
fn due_follows_the_table() {
    assert!(due("2.4.0", None, true));
    assert!(due("2.4.0", Some(""), true));
    assert!(due("2.4.0", Some("  "), true));
    assert!(!due("2.4.0", Some("2.4.0"), true));
    assert!(due("2.4.1", Some("2.4.0"), true));
    assert!(!due("2.3.0", Some("2.4.0"), true));
    assert!(!due("2.4.0", None, false));
    assert!(!due("2.4.1", Some("2.4.0"), false));
    assert!(!due("v2.4.0", Some("2.4.0"), true));
    assert!(due("v2.5.0", Some("v2.4.0"), true));
    assert!(!due("2.4.0", Some("v2.4.0"), true));
}

#[test]
fn find_takes_a_leading_v() {
    let all = releases();
    assert_eq!(
        find(&all, "2.3.0").map(|r| r.version.as_str()),
        Some("2.3.0")
    );
    assert_eq!(
        find(&all, "v2.3.0").map(|r| r.version.as_str()),
        Some("2.3.0")
    );
    assert!(find(&all, "9.9.9").is_none());
    assert!(find(&all, "").is_none());
    assert!(find(&[], "2.3.0").is_none());
}

#[test]
fn top_is_the_current_release_when_it_exists() {
    let all = releases();
    assert_eq!(
        top(&all, "2.3.0").map(|r| r.version.as_str()),
        Some("2.3.0")
    );
    assert_eq!(
        top(&all, "v2.4.0").map(|r| r.version.as_str()),
        Some("2.4.0")
    );
}

#[test]
fn top_falls_back_to_the_newest_not_newer_than_current() {
    let all = releases();
    assert_eq!(
        top(&all, "2.3.5").map(|r| r.version.as_str()),
        Some("2.3.0")
    );
    assert_eq!(
        top(&all, "2.0.1").map(|r| r.version.as_str()),
        Some("2.0.0")
    );
}

#[test]
fn top_falls_back_to_the_first_when_current_is_older_than_all() {
    let all = releases();
    assert_eq!(
        top(&all, "1.0.0").map(|r| r.version.as_str()),
        Some("2.4.0")
    );
}

#[test]
fn top_of_nothing_is_nothing() {
    assert!(top(&[], "2.4.0").is_none());
}

#[test]
fn a_newer_current_than_the_changelog_shows_the_newest_release() {
    let all = releases();
    assert_eq!(
        top(&all, "2.9.0").map(|r| r.version.as_str()),
        Some("2.4.0")
    );
}
