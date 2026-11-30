use super::*;
use crate::bots_build_ports::{BuildItem, ModelPick};
use crate::bots_ports::Reading;

struct Fixed(Option<Reading>);

impl LimitsGate for Fixed {
    fn reading(&self, _tool: &str) -> Option<Reading> {
        self.0.as_ref().map(|r| Reading {
            usable: r.usable,
            five_hour: r.five_hour,
            weekly: r.weekly,
        })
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
    }))
    .unwrap();
    assert_eq!(got.five_hour_share, 1.0);
}

#[test]
fn no_reading_fails() {
    assert_eq!(of(None).unwrap_err().reason, "unreadable");
}
