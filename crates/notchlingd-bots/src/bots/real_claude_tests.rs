use super::*;
use crate::bots_personal_wire::HoldSource;
use crate::delegate_claude_ops::SETTINGS_FILE;
use crate::limits_ops_tests::{rig, TempDir};
use notchling_engine::limits::sources::{AccountInfo, ClaudeSource, LaneInfo};
use notchling_engine::limits::usage::{AccountUsage, NamedWindow, UsageWindow};
use notchling_engine::settings::Settings;
use notchling_work::bots::personal::brain::{self, BrainPick, Choice};
use serde_json::json;

const NOW: f64 = 1_800_000_000.0;
const FIVE_HOURS: f64 = NOW + 3_600.0;
const WEEK: f64 = NOW + 200_000.0;

struct Used {
    id: &'static str,
    figures: Option<(f64, f64)>,
    opus: Option<f64>,
}

fn used(id: &'static str, session: f64, week: f64) -> Used {
    Used {
        id,
        figures: Some((session, week)),
        opus: None,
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
            week: Some(window(week, WEEK)),
            models: own.into_iter().collect(),
            fetched: NOW,
            ..AccountUsage::default()
        })
    }

    fn lanes(&self) -> Vec<LaneInfo> {
        Vec::new()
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

fn choice(account: &str, model: &str) -> Choice {
    Choice {
        tool: "claude".into(),
        account: account.into(),
        model: model.into(),
        effort: String::new(),
        window: None,
    }
}

#[test]
fn an_assistant_moves_past_an_account_over_the_bots_caps_and_back_at_its_reset() {
    let (_tmp, limits) = limits_with(vec![
        used("five", 65.0, 10.0),
        used("week", 65.0, 72.0),
        Used {
            opus: Some(75.0),
            ..used("own", 5.0, 5.0)
        },
        Used {
            figures: None,
            ..used("unread", 0.0, 0.0)
        },
        used("free", 5.0, 5.0),
    ]);
    let source = HoldSource { limits };
    let now_ms = (NOW * 1000.0) as i64;
    let all = |model: &str| ["five", "week", "own", "unread", "free"].map(|a| choice(a, model));
    let held = |model: &str| -> Vec<(String, i64)> {
        let holds = source.past_caps(&all(model), now_ms).into_iter();
        holds.map(|hold| (hold.account, hold.until)).collect()
    };
    let at = |secs: f64| (secs * 1000.0) as i64;
    let (five, week) = (at(FIVE_HOURS), at(WEEK));
    let opus = held("opus");
    assert_eq!(opus[0], ("five".to_string(), five));
    assert_eq!(opus[1], ("week".to_string(), week));
    assert_eq!(opus[2], ("own".to_string(), week));
    assert_eq!(opus[3].0, "unread");
    assert!(opus[3].1 > now_ms && opus[3].1 < five, "{opus:?}");
    assert_eq!(opus.len(), 4);
    let sonnet: Vec<String> = held("sonnet").into_iter().map(|(id, _)| id).collect();
    assert_eq!(sonnet, ["five", "week", "unread"]);
    let holds = source.past_caps(&all("opus"), now_ms);
    let BrainPick::Use { choice, .. } = brain::pick(&all("opus"), &holds, None, now_ms) else {
        panic!("no account taken");
    };
    assert_eq!(choice.account, "free");
}

#[test]
fn only_a_tool_that_claims_its_account_is_held_to_the_bots_caps() {
    let (_tmp, limits) = limits_with(vec![used("full", 90.0, 90.0)]);
    let source = HoldSource { limits };
    let other = Choice {
        tool: "codex".into(),
        ..choice("full", "gpt")
    };
    assert!(source.past_caps(&[other], 0).is_empty());
}
