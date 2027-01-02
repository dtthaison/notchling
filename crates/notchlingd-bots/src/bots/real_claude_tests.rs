use super::*;
use crate::bots_first_asks::FirstAsks;
use crate::bots_personal_brain::Run;
use crate::bots_personal_wire::pool_from;
use crate::delegate_claude_ops::SETTINGS_FILE;
use crate::limits_ops_tests::{rig, TempDir};
use notchling_engine::limits::sources::{AccountInfo, ClaudeSource, LaneInfo};
use notchling_engine::limits::usage::{AccountUsage, NamedWindow, UsageWindow};
use notchling_engine::settings::Settings;
use notchling_local_api::wire::ops::DELEGATE_CLAUDE_ACCOUNT;
use serde_json::json;

const NOW: f64 = 1_800_000_000.0;
const FIVE_HOURS: f64 = NOW + 3_600.0;
const WEEK: f64 = NOW + 200_000.0;
const DAY: f64 = 86_400.0;

struct Used {
    id: &'static str,
    figures: Option<(f64, f64)>,
    opus: Option<f64>,
    week_resets: f64,
}

fn used(id: &'static str, session: f64, week: f64) -> Used {
    Used {
        id,
        figures: Some((session, week)),
        opus: None,
        week_resets: WEEK,
    }
}

struct Accounts(Vec<Used>);

fn window(percent: f64, resets_at: f64) -> UsageWindow {
    UsageWindow {
        percent,
        resets_at: Some(resets_at),
    }
}

impl ClaudeSource for Accounts {
    fn sync_usage(&self) {}

    fn accounts(&self) -> Vec<AccountInfo> {
        let info = |one: &Used| AccountInfo {
            id: one.id.into(),
            email: format!("{}@example.invalid", one.id),
            needs_login: false,
        };
        self.0.iter().map(info).collect()
    }

    fn active_id(&self) -> Option<String> {
        self.0.first().map(|one| one.id.into())
    }

    fn usage(&self, id: &str) -> Option<AccountUsage> {
        let one = self.0.iter().find(|one| one.id == id)?;
        let (session, week) = one.figures?;
        let own = one.opus.map(|percent| NamedWindow {
            name: "Opus".into(),
            window: window(percent, WEEK),
        });
        Some(AccountUsage {
            session: Some(window(session, FIVE_HOURS)),
            week: Some(window(week, one.week_resets)),
            models: own.into_iter().collect(),
            fetched: NOW,
            ..AccountUsage::default()
        })
    }

    fn lanes(&self) -> Vec<LaneInfo> {
        let lane = |one: &Used| LaneInfo {
            name: one.id.into(),
            path: format!("lanes/{}", one.id),
            account_id: one.id.into(),
            email: format!("{}@example.invalid", one.id),
            temporary: false,
        };
        self.0.iter().skip(1).map(lane).collect()
    }

    fn switch_to(&self, _: &str) -> Result<(), String> {
        panic!("a switch was made");
    }

    fn switch_lane(&self, _: &str, _: &str) -> Result<(), String> {
        panic!("a lane was switched");
    }
}

fn limits_with(accounts: Vec<Used>) -> (TempDir, Arc<LimitsOps>) {
    let (tmp, _flag, _room, limits) = rig();
    let data = tmp.path("claude-data");
    std::fs::create_dir_all(&data).expect("a data folder");
    let on: Vec<&str> = accounts.iter().map(|one| one.id).collect();
    Settings::open(&data.join(SETTINGS_FILE))
        .expect("settings")
        .set("delegateClaudeAccounts", json!(on))
        .expect("the accounts turned on");
    let limits = limits.with_delegate_in(&data);
    limits.set_claude_delegate(Arc::new(Accounts(accounts)));
    (tmp, Arc::new(limits))
}

fn weekly_for(accounts: Vec<Used>, model: &str) -> Option<f64> {
    let (tmp, limits) = limits_with(accounts);
    let gate = RealLimits::new(limits, tmp.path("quota"));
    let found = gate.reading_for("claude", model, true).expect("an account");
    found.expect("a reading").reading.weekly
}

#[test]
fn the_room_for_a_bot_is_read_for_the_model_it_runs() {
    let accounts = || {
        vec![Used {
            opus: Some(90.0),
            ..used("main", 5.0, 30.0)
        }]
    };
    assert_eq!(weekly_for(accounts(), "claude-sonnet-5-6"), Some(30.0));
    assert_eq!(weekly_for(accounts(), "claude-opus-5-6"), Some(90.0));
    assert_eq!(weekly_for(accounts(), ""), Some(90.0));
}

#[test]
fn a_bot_with_an_unread_account_reads_the_free_main_one() {
    let unread = Used {
        figures: None,
        ..used("helper", 0.0, 0.0)
    };
    let weekly = weekly_for(vec![used("main", 10.0, 12.0), unread], "opus");
    assert_eq!(weekly, Some(12.0));
}

#[test]
fn an_assistant_whose_first_account_is_full_gets_the_one_that_resets_first() {
    let resets_in = |id, days: f64| Used {
        week_resets: NOW + days * DAY,
        ..used(id, 5.0, 5.0)
    };
    let (_tmp, limits) = limits_with(vec![
        used("main", 5.0, 5.0),
        used("b", 65.0, 10.0),
        resets_in("c", 6.0),
        resets_in("d", 3.0),
    ]);
    let suggested = json!({"tool": "claude", "model": "opus", "account": "b"});
    let picks = json!({ "picks": [suggested] }).to_string();
    let run: Run = Arc::new(move |_, _| Ok(picks.clone()));
    let asks = (&FirstAsks::default(), NOW);
    let choices = pool_from(&run, "judge", asks, &|_, _| None).expect("the choices");
    let accounts: Vec<&str> = choices.iter().map(|c| c.account.as_str()).collect();
    assert_eq!(accounts, ["auto"]);
    let claim = json!({"account": accounts[0], "model": "opus", "bot": true});
    let taken = limits.claude_call(None, DELEGATE_CLAUDE_ACCOUNT, &claim);
    assert_eq!(taken.expect("a claim")["id"], "d");
}
