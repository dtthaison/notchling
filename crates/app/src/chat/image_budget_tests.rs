use super::image_budget::Budget;

#[test]
fn pictures_past_the_byte_budget_go_oldest_first() {
    let mut budget = Budget::new(100, 10);
    assert!(budget.used(&"a", Some(40)).is_empty());
    assert!(budget.used(&"b", Some(40)).is_empty());
    assert!(budget.used(&"a", None).is_empty());
    assert_eq!(budget.used(&"c", Some(40)), vec!["b"]);
    assert_eq!(budget.held(), (2, 80));
}

#[test]
fn pictures_past_the_count_go_and_the_one_in_use_stays() {
    let mut budget = Budget::new(u64::MAX, 2);
    budget.used(&1, Some(1));
    budget.used(&2, Some(1));
    assert_eq!(budget.used(&3, Some(1)), vec![1]);
    let mut big = Budget::new(10, 5);
    assert!(big.used(&"huge", Some(1_000)).is_empty());
    assert_eq!(big.used(&"next", Some(1)), vec!["huge"]);
    assert_eq!(big.held(), (1, 1));
}

#[test]
fn what_the_last_two_frames_showed_is_not_dropped() {
    let mut budget = Budget::new(50, 10);
    budget.used(&"old", Some(20));
    budget.frame();
    budget.frame();
    budget.used(&"a", Some(30));
    budget.frame();
    assert_eq!(budget.used(&"b", Some(30)), vec!["old"]);
    assert_eq!(
        budget.held(),
        (2, 60),
        "a was on screen: over budget for now"
    );
    assert!(budget.recent(&"a"));
    budget.frame();
    budget.touch(&"b");
    budget.frame();
    assert_eq!(budget.used(&"b", None), vec!["a"]);
    assert_eq!(budget.held(), (1, 30));
}

#[test]
fn a_replaced_picture_is_forgotten_with_its_bytes() {
    let mut budget = Budget::new(100, 10);
    budget.used(&"a", Some(40));
    budget.used(&"b", Some(40));
    budget.forget(&"a");
    budget.forget(&"never");
    assert_eq!(budget.held(), (1, 40));
    assert!(budget.used(&"c", Some(60)).is_empty());
}

#[test]
fn a_picture_still_loading_counts_once_its_size_is_known() {
    let mut budget = Budget::new(50, 10);
    assert!(budget.used(&"a", None).is_empty());
    assert_eq!(budget.held(), (1, 0));
    assert!(budget.used(&"a", Some(30)).is_empty());
    assert!(budget.used(&"a", Some(30)).is_empty());
    assert_eq!(budget.held(), (1, 30));
}
