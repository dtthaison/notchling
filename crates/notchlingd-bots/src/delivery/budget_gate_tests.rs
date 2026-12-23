use super::*;

const NOW: u64 = 1_798_020_000;

fn budget(daily: u64, weekly: u64) -> Budget {
    Budget {
        daily_tokens: daily,
        weekly_tokens: weekly,
        ..Budget::default()
    }
}

fn used(tokens: u64) -> Vec<Use> {
    vec![Use {
        at: NOW - 60,
        tokens,
        dollars: 0.0,
    }]
}

#[test]
fn no_budget_never_waits() {
    assert_eq!(waits(&Budget::default(), Some(&used(9_000_000)), NOW), None);
}

#[test]
fn under_the_budget_goes() {
    assert_eq!(waits(&budget(1_000, 5_000), Some(&used(999)), NOW), None);
}

#[test]
fn a_spent_day_waits_until_midnight_utc() {
    let Some(BudgetHold::Spent(resets)) = waits(&budget(1_000, 5_000), Some(&used(1_000)), NOW)
    else {
        panic!("not spent");
    };
    assert_eq!(resets, budget::day_start(NOW) + budget::DAY_SECS);
}

#[test]
fn a_spent_week_waits_until_monday() {
    let Some(BudgetHold::Spent(resets)) = waits(&budget(0, 1_000), Some(&used(2_000)), NOW) else {
        panic!("not spent");
    };
    assert!(resets > budget::day_start(NOW) + budget::DAY_SECS - 1);
    assert_eq!(resets % budget::DAY_SECS, 0);
}

#[test]
fn spend_that_cannot_be_read_is_unknown_not_spent() {
    assert_eq!(
        waits(&budget(1_000, 5_000), None, NOW),
        Some(BudgetHold::Unknown)
    );
    assert_eq!(waits(&Budget::default(), None, NOW), None);
}
