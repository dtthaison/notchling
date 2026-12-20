use super::earned::{history, holds, needs_person, record_revert, reset, KEEP};
use super::tier::Tier;
use crate::sessions::testutil::TempDir;

#[test]
fn nothing_kept_means_no_tier_is_held() {
    let tmp = TempDir::new("earned-empty");
    let data = tmp.path("data");
    let kept = holds(&data, "octo/hello").expect("read");
    assert!(kept.is_empty());
    assert!(!needs_person(&kept, Tier::T0));
    assert!(!needs_person(&kept, Tier::T1));
    assert!(needs_person(&kept, Tier::T2));
}

#[test]
fn a_revert_holds_its_tier_until_reset() {
    let tmp = TempDir::new("earned-revert");
    let data = tmp.path("data");
    assert!(record_revert(&data, "Octo/Hello", Tier::T1, Some(9), "train", 5).expect("record"));
    let kept = holds(&data, "octo/hello").expect("read");
    assert_eq!(kept.len(), 1);
    assert_eq!(kept[0].tier, Tier::T1);
    assert_eq!(kept[0].pull, Some(9));
    assert!(needs_person(&kept, Tier::T1));
    assert!(!needs_person(&kept, Tier::T0));
    assert!(!record_revert(&data, "octo/hello", Tier::T1, Some(10), "train", 6).expect("again"));
    assert!(holds(&data, "octo/other").expect("other").is_empty());
    let gone = reset(&data, "octo/hello", &[Tier::T1], "app", 7).expect("reset");
    assert_eq!(gone, vec![Tier::T1]);
    assert!(holds(&data, "octo/hello").expect("read").is_empty());
    let log = history(&data, Some("octo/hello")).expect("log");
    assert_eq!(log.len(), 2);
    assert_eq!(log[0].action, "reset");
    assert_eq!(log[1].action, "revert");
}

#[test]
fn a_t2_revert_is_not_kept_since_t2_always_waits() {
    let tmp = TempDir::new("earned-t2");
    let data = tmp.path("data");
    assert!(!record_revert(&data, "octo/hello", Tier::T2, None, "train", 1).expect("record"));
    assert!(holds(&data, "octo/hello").expect("read").is_empty());
}

#[test]
fn reset_with_no_tier_clears_every_hold_and_reset_of_nothing_changes_nothing() {
    let tmp = TempDir::new("earned-reset-all");
    let data = tmp.path("data");
    record_revert(&data, "octo/hello", Tier::T0, None, "train", 1).expect("t0");
    record_revert(&data, "octo/hello", Tier::T1, None, "train", 2).expect("t1");
    let gone = reset(&data, "octo/hello", &[Tier::T0], "app", 3).expect("one");
    assert_eq!(gone, vec![Tier::T0]);
    let gone = reset(&data, "octo/hello", &[Tier::T0], "app", 4).expect("none");
    assert!(gone.is_empty());
    let gone = reset(&data, "octo/hello", &[], "app", 5).expect("all");
    assert_eq!(gone, vec![Tier::T1]);
    assert_eq!(history(&data, None).expect("log").len(), 4);
}

#[test]
fn the_log_keeps_only_the_newest_events() {
    let tmp = TempDir::new("earned-keep");
    let data = tmp.path("data");
    for i in 0..(KEEP as u64 / 2 + 5) {
        record_revert(&data, "octo/hello", Tier::T0, None, "train", i).expect("record");
        reset(&data, "octo/hello", &[], "app", i).expect("reset");
    }
    assert_eq!(history(&data, None).expect("log").len(), KEEP);
}
