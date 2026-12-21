use super::*;

fn approval(hash: &str) -> Approval {
    Approval {
        project: "/p".to_string(),
        set: "fast".to_string(),
        hash: hash.to_string(),
        by: "mac".to_string(),
        at: "2026-12-10T00:00:00Z".to_string(),
        from: None,
    }
}

#[test]
fn a_set_never_approved_is_not_approved() {
    assert_eq!(SetState::of(None, "abc"), SetState::NotApproved);
}

#[test]
fn the_same_hash_is_approved_and_another_is_changed() {
    let a = approval("abc");
    assert_eq!(SetState::of(Some(&a), "abc"), SetState::Approved);
    assert_eq!(SetState::of(Some(&a), "abd"), SetState::Changed);
}

#[test]
fn states_round_trip_through_their_names() {
    for state in [SetState::Approved, SetState::Changed, SetState::NotApproved] {
        assert_eq!(SetState::parse(state.as_str()), Some(state));
    }
    assert_eq!(SetState::parse("invalid"), None);
}
