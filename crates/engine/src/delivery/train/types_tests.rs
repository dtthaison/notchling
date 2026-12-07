use super::types::{ref_name, Eject, Flaky, Member};

#[test]
fn a_ref_name_carries_the_branch_and_number() {
    assert_eq!(ref_name("main", 5), Some("train/main/5".to_string()));
    assert_eq!(
        ref_name("release/1.x", 12),
        Some("train/release/1.x/12".to_string())
    );
}

#[test]
fn a_zero_number_has_no_ref() {
    assert_eq!(ref_name("main", 0), None);
}

#[test]
fn a_bad_branch_has_no_ref() {
    for branch in ["", "-x", "a..b", "a b", "a/", "/a", ".hidden", "x.lock"] {
        assert_eq!(ref_name(branch, 1), None, "{branch}");
    }
}

#[test]
fn persisted_types_round_trip() {
    let member = Member {
        number: 4,
        head: "abc".into(),
    };
    let eject = Eject {
        number: 4,
        head: "abc".into(),
        reason: "failed unit twice".into(),
    };
    let flaky = Flaky {
        test: "t".into(),
        check: "unit".into(),
        os: Some("macos".into()),
        evidence: vec!["https://x.test/1".into()],
    };
    let text = serde_json::to_string(&(&member, &eject, &flaky)).expect("serialize");
    let back: (Member, Eject, Flaky) = serde_json::from_str(&text).expect("parse");
    assert_eq!(back, (member, eject, flaky));
}
