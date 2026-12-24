use super::budget::{
    admit, day_start, held, standing, totals, week_start, Admit, Budget, Limit, Origin, Use,
    DAY_SECS, WEEK_SECS,
};
use super::config::parse_lenient;
use super::edit::{apply, render};

const COMMITTED: &str = include_str!("../../../../.notchling/delivery.json");

const WEDNESDAY: u64 = 1_798_020_000;
const MONDAY: u64 = 1_797_811_200;

fn used(at: u64, tokens: u64, dollars: f64) -> Use {
    Use {
        at,
        tokens,
        dollars,
    }
}

fn tokens(daily: u64, weekly: u64) -> Budget {
    Budget {
        daily_tokens: daily,
        weekly_tokens: weekly,
        ..Budget::default()
    }
}

#[test]
fn windows_start_at_midnight_and_monday_utc() {
    assert_eq!(week_start(WEDNESDAY), MONDAY);
    assert_eq!(week_start(MONDAY), MONDAY);
    assert_eq!(week_start(MONDAY - 1), MONDAY - WEEK_SECS);
    assert_eq!(day_start(WEDNESDAY), WEDNESDAY - 10 * 3600);
}

#[test]
fn counting_splits_the_day_from_the_week_and_drops_the_rest() {
    let uses = [
        used(WEDNESDAY - 3600, 100, 1.0),
        used(WEDNESDAY - DAY_SECS, 200, 2.0),
        used(MONDAY - 1, 400, 4.0),
        used(WEDNESDAY + 1, 800, 8.0),
    ];
    let got = totals(&uses, WEDNESDAY);
    assert_eq!(got.day_tokens, 100);
    assert_eq!(got.week_tokens, 300);
    assert_eq!(got.day_dollars, 1.0);
    assert_eq!(got.week_dollars, 3.0);
}

#[test]
fn a_cap_at_or_under_the_total_is_spent_and_resets_at_the_window_end() {
    let uses = [used(WEDNESDAY - 60, 500, 0.0)];
    let fine = standing(&tokens(501, 0), &uses, WEDNESDAY);
    assert!(fine.spent.is_none());
    let day = standing(&tokens(500, 0), &uses, WEDNESDAY).spent.unwrap();
    assert_eq!(day.limits, vec![Limit::DailyTokens]);
    assert_eq!(day.resets_at, day_start(WEDNESDAY) + DAY_SECS);
    let week = standing(&tokens(0, 500), &uses, WEDNESDAY).spent.unwrap();
    assert_eq!(week.limits, vec![Limit::WeeklyTokens]);
    assert_eq!(week.resets_at, MONDAY + WEEK_SECS);
    let both = standing(&tokens(500, 500), &uses, WEDNESDAY).spent.unwrap();
    assert_eq!(both.resets_at, MONDAY + WEEK_SECS);
}

#[test]
fn dollars_count_beside_tokens() {
    let budget = Budget {
        daily_dollars: 2.5,
        ..Budget::default()
    };
    let uses = [used(WEDNESDAY - 5, 1, 1.5), used(WEDNESDAY - 4, 1, 1.0)];
    let spent = standing(&budget, &uses, WEDNESDAY).spent.unwrap();
    assert_eq!(spent.limits, vec![Limit::DailyDollars]);
}

#[test]
fn a_new_day_frees_the_daily_cap_but_not_the_weekly_one() {
    let uses = [used(WEDNESDAY - 60, 500, 0.0)];
    let next_day = day_start(WEDNESDAY) + DAY_SECS + 5;
    assert!(standing(&tokens(500, 0), &uses, next_day).spent.is_none());
    assert!(standing(&tokens(0, 500), &uses, next_day).spent.is_some());
    assert!(standing(&tokens(0, 500), &uses, MONDAY + WEEK_SECS + 1)
        .spent
        .is_none());
}

#[test]
fn work_started_by_hand_is_warned_and_autonomous_work_waits() {
    let uses = [used(WEDNESDAY - 60, 500, 0.0)];
    let spent = standing(&tokens(500, 0), &uses, WEDNESDAY);
    assert!(matches!(admit(&spent, Origin::User), Admit::Warn(_)));
    assert!(matches!(admit(&spent, Origin::Autonomous), Admit::Wait(_)));
    let open = standing(&tokens(900, 0), &uses, WEDNESDAY);
    assert_eq!(admit(&open, Origin::Autonomous), Admit::Go);
    assert_eq!(admit(&open, Origin::User), Admit::Go);
}

#[test]
fn a_merge_hold_fails_closed_when_the_spend_cannot_be_read() {
    let uses = [used(WEDNESDAY - 60, 500, 0.0)];
    assert!(held(&tokens(500, 0), Some(&uses), WEDNESDAY));
    assert!(!held(&tokens(900, 0), Some(&uses), WEDNESDAY));
    assert!(held(&tokens(900, 0), None, WEDNESDAY));
    assert!(!held(&Budget::default(), None, WEDNESDAY));
}

#[test]
fn no_budget_holds_nothing() {
    let uses = [used(WEDNESDAY - 60, u64::MAX, 0.0)];
    assert!(standing(&Budget::default(), &uses, WEDNESDAY)
        .spent
        .is_none());
}

fn base() -> String {
    let none = [("budget.dailyDollars", "0"), ("budget.weeklyDollars", "0")];
    apply(Some(COMMITTED), &none).unwrap().content
}

#[test]
fn the_budget_round_trips_through_the_file() {
    let edit = apply(
        Some(&base()),
        &[
            ("budget.dailyTokens", "2000000"),
            ("budget.weeklyTokens", "9000000"),
            ("budget.dailyDollars", "12.5"),
        ],
    )
    .unwrap();
    let again = parse_lenient(&edit.content).unwrap();
    assert_eq!(again.budget.daily_tokens, 2_000_000);
    assert_eq!(again.budget.weekly_tokens, 9_000_000);
    assert_eq!(again.budget.daily_dollars, 12.5);
    assert_eq!(again.budget.weekly_dollars, 0.0);
    assert_eq!(render(&again), edit.content);
    assert!(edit.content.contains("\"budget\": {"));
    assert!(!edit.content.contains("weeklyDollars"));
    let keys: Vec<&str> = edit.changes.iter().map(|c| c.key.as_str()).collect();
    assert_eq!(
        keys,
        vec![
            "budget.dailyDollars",
            "budget.dailyTokens",
            "budget.weeklyTokens"
        ]
    );
    assert!(edit.unknown.is_empty());
}

#[test]
fn an_unset_budget_leaves_the_file_as_it_was() {
    assert!(!base().contains("budget"));
    let set = apply(Some(&base()), &[("budget.dailyTokens", "5")]).unwrap();
    let clear = apply(Some(&set.content), &[("budget.dailyTokens", "0")]).unwrap();
    assert_eq!(clear.content, base());
}

#[test]
fn a_budget_that_does_not_fit_is_refused() {
    for (key, value) in [
        ("budget.dailyTokens", "-1"),
        ("budget.dailyDollars", "-3"),
        ("budget.dailyDollars", "\"lots\""),
        ("budget.dailyTokens", "2000000000000"),
        ("budget.other", "1"),
    ] {
        assert!(
            apply(Some(COMMITTED), &[(key, value)]).is_err(),
            "{key} {value}"
        );
    }
    assert!(apply(
        Some(COMMITTED),
        &[("budget.dailyTokens", "10"), ("budget.weeklyTokens", "5")]
    )
    .is_err());
}

#[test]
fn an_unknown_budget_key_is_named() {
    let text = r#"{"version":1,"approvers":["a"],"budget":{"dailyTokens":5,"hourly":1}}"#;
    let config = parse_lenient(text).unwrap();
    assert_eq!(config.unknown_keys(), vec!["budget.hourly".to_string()]);
    assert_eq!(config.budget.daily_tokens, 5);
}
