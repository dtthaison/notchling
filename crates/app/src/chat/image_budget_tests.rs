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
fn a_picture_still_loading_counts_once_its_size_is_known() {
    let mut budget = Budget::new(50, 10);
    assert!(budget.used(&"a", None).is_empty());
    assert_eq!(budget.held(), (1, 0));
    assert!(budget.used(&"a", Some(30)).is_empty());
    assert!(budget.used(&"a", Some(30)).is_empty());
    assert_eq!(budget.held(), (1, 30));
}
