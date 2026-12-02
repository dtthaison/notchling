use super::*;
use crate::bots_build_ports::{BuildItem, ModelPick};
use crate::bots_build_week::BotUsage;
use crate::bots_ports::Reading;

struct Fixed(Option<Reading>);

impl LimitsGate for Fixed {
    fn reading(&self, _tool: &str) -> Option<Reading> {
        self.0
    }
}

fn request() -> BudgetRequest {
    BudgetRequest {
        item: BuildItem {
            organization: "o".into(),
            project: "p".into(),
            item: "i".into(),
            run: None,
        },
        pick: ModelPick {
            tool: "claude".into(),
            model: "m".into(),
            effort: "high".into(),
        },
        now_ms: 0,
    }
}

fn of(reading: Option<Reading>) -> Result<BudgetResult, BuildFailure> {
    RealBudget::new(Arc::new(Fixed(reading))).budget(request())
}

#[test]
fn percent_becomes_a_share() {
    let got = of(Some(Reading {
        usable: true,
        five_hour: Some(40.0),
        weekly: Some(65.0),
        weekly_resets_at: None,
        five_hour_resets_at: None,
    }))
    .unwrap();
    assert_eq!(got.five_hour_share, 0.4);
    assert_eq!(got.week_share, 0.65);
}

#[test]
fn an_unusable_tool_reads_as_full() {
    let got = of(Some(Reading {
        usable: false,
        five_hour: None,
        weekly: None,
        weekly_resets_at: None,
        five_hour_resets_at: None,
    }))
    .unwrap();
    assert_eq!(got.five_hour_share, 1.0);
}

#[test]
fn no_reading_fails() {
    assert_eq!(of(None).unwrap_err().reason, "unreadable");
}

struct Share(f64);

impl BotUsage for Share {
    fn share_of_week(&self, _now_ms: i64) -> Result<f64, BuildFailure> {
        Ok(self.0)
    }
}

fn reading(five: f64, week: f64) -> Reading {
    Reading {
        usable: true,
        five_hour: Some(five),
        weekly: Some(week),
        weekly_resets_at: Some(2_000.0),
        five_hour_resets_at: Some(1_000.0),
    }
}

fn with_usage(share: f64, reading: Reading) -> BudgetResult {
    RealBudget::with_usage(Arc::new(Fixed(Some(reading))), Arc::new(Share(share)))
        .budget(request())
        .unwrap()
}

#[test]
fn the_bot_week_share_is_the_bots_part_of_the_week_window() {
    let got = with_usage(0.5, reading(10.0, 40.0));
    assert!((got.bot_week_share - 0.2).abs() < 1e-9);
    assert_eq!(got.resets_at, None);
    let high = with_usage(0.8, reading(10.0, 40.0));
    assert!((high.bot_week_share - 0.32).abs() < 1e-9);
    assert_eq!(high.resets_at, Some(2_000_000));
}

#[test]
fn the_bot_week_share_is_zero_without_a_usage_source() {
    let got = of(Some(reading(10.0, 40.0))).unwrap();
    assert_eq!(got.bot_week_share, 0.0);
}

#[test]
fn a_hold_carries_the_reset_of_its_own_window() {
    let five = with_usage(0.0, reading(70.0, 10.0));
    assert_eq!(five.resets_at, Some(1_000_000));
    let week = with_usage(0.0, reading(70.0, 75.0));
    assert_eq!(week.resets_at, Some(2_000_000));
    let calm = with_usage(0.0, reading(10.0, 10.0));
    assert_eq!(calm.resets_at, None);
}
