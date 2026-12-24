use super::image_budget::Budget;

#[test]
fn pictures_past_the_byte_budget_go_oldest_first() {
    let mut budget = Budget::new(100, 10);
    budget.finished(&"a", 40);
    budget.finished(&"b", 40);
    budget.touch(&"a");
    budget.finished(&"c", 40);
    assert!(budget.over());
    let mark = budget.mark();
    assert_eq!(budget.sweep(mark, &[]), vec!["b"]);
    assert_eq!(budget.held(), (2, 80));
}

#[test]
fn pictures_past_the_count_go() {
    let mut budget = Budget::new(u64::MAX, 2);
    for key in [1, 2, 3] {
        budget.finished(&key, 1);
    }
    let mark = budget.mark();
    assert_eq!(budget.sweep(mark, &[]), vec![1]);
}

#[test]
fn a_lone_picture_over_the_limit_stays_while_drawn_and_goes_after() {
    let mut budget = Budget::new(10, 5);
    budget.finished(&"huge", 1_000);
    assert!(budget.over());
    let mark = budget.mark();
    budget.touch(&"huge");
    assert!(budget.sweep(mark, &[]).is_empty());
    let mark = budget.mark();
    assert_eq!(budget.sweep(mark, &[]), vec!["huge"]);
    assert_eq!(budget.held(), (0, 0));
}

#[test]
fn a_picture_the_full_redraw_drew_stays_however_often_others_redrew() {
    let mut budget = Budget::new(50, 10);
    budget.finished(&"cached", 30);
    budget.finished(&"gone", 30);
    budget.finished(&"root", 30);
    for _ in 0..100 {
        budget.touch(&"root");
    }
    let mark = budget.mark();
    budget.touch(&"root");
    budget.touch(&"cached");
    assert_eq!(budget.sweep(mark, &[]), vec!["gone"]);
    assert_eq!(
        budget.held(),
        (2, 60),
        "both are on screen: over budget meanwhile"
    );
}

#[test]
fn two_windows_with_pictures_cannot_push_each_other_out() {
    let mut budget = Budget::new(50, 10);
    budget.finished(&"left", 40);
    budget.finished(&"right", 40);
    for _ in 0..3 {
        let mark = budget.mark();
        budget.touch(&"left");
        budget.touch(&"right");
        assert!(budget.sweep(mark, &[]).is_empty());
    }
    assert_eq!(budget.held(), (2, 80));
}

#[test]
fn a_picture_still_loading_is_never_dropped() {
    let mut budget = Budget::new(10, 1);
    budget.touch(&"loading");
    budget.finished(&"a", 40);
    budget.finished(&"b", 40);
    let mark = budget.mark();
    assert_eq!(budget.sweep(mark, &["loading"]), vec!["a", "b"]);
    assert_eq!(budget.held(), (0, 0));
}

#[test]
fn a_replaced_picture_goes_once_nothing_draws_it() {
    let mut budget = Budget::new(1_000, 10);
    budget.finished(&"old", 40);
    budget.finished(&"new", 40);
    let mark = budget.mark();
    budget.touch(&"old");
    assert!(budget.sweep(mark, &["old"]).is_empty());
    let mark = budget.mark();
    budget.touch(&"new");
    assert_eq!(budget.sweep(mark, &["old", "never"]), vec!["old"]);
    assert_eq!(budget.held(), (1, 40));
}
