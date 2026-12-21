use super::date::{civil, days_from_civil, iso_week, week_start, ymd, DAY};

fn at(year: i64, month: u32, day: u32) -> u64 {
    u64::try_from(days_from_civil(year, month, day)).expect("after 1970") * DAY
}

#[test]
fn a_known_epoch_is_the_known_day() {
    assert_eq!(ymd(1_700_000_000), "2023-11-14");
    assert_eq!(days_from_civil(2026, 12, 5), 20_792);
    assert_eq!(civil(20_792), (2026, 12, 5));
}

#[test]
fn civil_and_days_round_trip_over_many_years() {
    for days in (-800_000..800_000).step_by(37) {
        let (y, m, d) = civil(days);
        assert_eq!(days_from_civil(y, m, d), days, "{y}-{m}-{d}");
    }
}

#[test]
fn ymd_handles_leap_days_and_the_epoch() {
    assert_eq!(ymd(0), "1970-01-01");
    assert_eq!(ymd(at(2024, 2, 29)), "2024-02-29");
    assert_eq!(ymd(at(2024, 2, 29) + DAY), "2024-03-01");
    assert_eq!(ymd(at(2100, 2, 28) + DAY), "2100-03-01");
    assert_eq!(ymd(at(2000, 12, 31) + 86_399), "2000-12-31");
}

#[test]
fn iso_week_of_a_saturday_in_december() {
    assert_eq!(iso_week(at(2026, 12, 5)), "2026-W49");
    assert_eq!(iso_week(at(2026, 12, 5) + 43_200), "2026-W49");
}

#[test]
fn iso_week_at_the_year_edges() {
    assert_eq!(iso_week(at(2026, 1, 1)), "2026-W01");
    assert_eq!(iso_week(at(2021, 1, 3)), "2020-W53");
    assert_eq!(iso_week(at(2024, 12, 30)), "2025-W01");
    assert_eq!(iso_week(0), "1970-W01");
}

#[test]
fn iso_week_changes_on_monday_at_midnight() {
    let monday = at(2026, 11, 30);
    assert_eq!(iso_week(monday - 1), "2026-W48");
    assert_eq!(iso_week(monday), "2026-W49");
    assert_eq!(iso_week(monday + 7 * DAY - 1), "2026-W49");
    assert_eq!(iso_week(monday + 7 * DAY), "2026-W50");
}

#[test]
fn week_start_is_the_monday_before() {
    let saturday = at(2026, 12, 5) + 43_200;
    let start = week_start(saturday);
    assert_eq!(start, at(2026, 11, 30));
    assert_eq!(ymd(start), "2026-11-30");
    assert_eq!(week_start(start), start);
    assert_eq!(week_start(start + 7 * DAY - 1), start);
}

#[test]
fn week_start_is_always_a_monday() {
    for day in 7..400u64 {
        let start = week_start(day * DAY + 1234);
        let days = i64::try_from(start / DAY).expect("small");
        assert_eq!((days + 3).rem_euclid(7), 0, "day {day}");
        assert_eq!(start % DAY, 0);
        assert!(start <= day * DAY + 1234);
    }
}

#[test]
fn week_start_near_the_epoch_does_not_underflow() {
    assert_eq!(week_start(0), 0);
    assert_eq!(week_start(3 * DAY), 0);
}
