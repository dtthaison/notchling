use super::*;
use notchling_engine::limits::sources::{AccountInfo, LaneInfo};
use notchling_engine::limits::usage::{AccountUsage, UsageWindow};
use std::sync::atomic::{AtomicU32, Ordering};

struct Fake {
    active: &'static str,
    lanes: Vec<LaneInfo>,
    opened: AtomicU32,
}

fn window(percent: f64) -> Option<UsageWindow> {
    Some(UsageWindow {
        percent,
        resets_at: Some(1_800_003_600.0),
    })
}

fn lane(id: &str) -> LaneInfo {
    LaneInfo {
        name: format!("lane-{id}"),
        path: format!("/lanes/{id}/"),
        account_id: id.to_string(),
        email: format!("{id}@x.com"),
    }
}

impl Fake {
    fn new(lanes: Vec<LaneInfo>) -> Fake {
        Fake {
            active: "a",
            lanes,
            opened: AtomicU32::new(0),
        }
    }
}

impl ClaudeSource for Fake {
    fn sync_usage(&self) {}
    fn accounts(&self) -> Vec<notchling_engine::limits::sources::AccountInfo> {
        ["a", "b", "c"]
            .iter()
            .map(|id| AccountInfo {
                id: id.to_string(),
                email: format!("{id}@x.com"),
                needs_login: *id == "c",
            })
            .collect()
    }
    fn active_id(&self) -> Option<String> {
        Some(self.active.to_string())
    }
    fn usage(&self, id: &str) -> Option<AccountUsage> {
        let (session, week) = match id {
            "a" => (10.0, 70.0),
            "b" => (30.0, 20.0),
            _ => return None,
        };
        Some(AccountUsage {
            session: window(session),
            week: window(week),
            fetched: 1_800_000_000.0,
            ..AccountUsage::default()
        })
    }
    fn lanes(&self) -> Vec<LaneInfo> {
        self.lanes.clone()
    }
    fn switch_to(&self, _: &str) -> Result<(), String> {
        panic!("a switch was made");
    }
    fn switch_lane(&self, _: &str, _: &str) -> Result<(), String> {
        panic!("a lane was switched");
    }
    fn open_lane(&self, id: &str) -> Result<String, String> {
        self.opened.fetch_add(1, Ordering::SeqCst);
        Ok(format!("/lanes/new-{id}"))
    }
}

fn on(list: &[&str]) -> Vec<String> {
    list.iter().map(|s| s.to_string()).collect()
}

fn picked(choice: Result<Choice, String>) -> (String, Option<String>) {
    match choice {
        Ok(Choice::On(account, dir)) => (account.id, dir),
        Ok(Choice::Refused(r)) => panic!("refused: {}", r.code()),
        Err(e) => panic!("failed: {e}"),
    }
}

#[test]
fn room_is_the_larger_of_session_and_week() {
    let accounts = accounts_of(&Fake::new(vec![]));
    let used: Vec<Option<f64>> = accounts.iter().map(|a| a.used).collect();
    assert_eq!(used, vec![Some(70.0), Some(30.0), None]);
    assert!(accounts[2].needs_login);
}

#[test]
fn the_caller_is_the_lane_whose_folder_it_runs_in_or_the_active_account() {
    let fake = Fake::new(vec![lane("b")]);
    assert_eq!(
        caller_account(&fake, Some("/lanes/b")).as_deref(),
        Some("b")
    );
    assert_eq!(
        caller_account(&fake, Some("/lanes/b/")).as_deref(),
        Some("b")
    );
    assert_eq!(
        caller_account(&fake, Some("/elsewhere")).as_deref(),
        Some("a")
    );
    assert_eq!(caller_account(&fake, None).as_deref(), Some("a"));
}

#[test]
fn auto_takes_the_other_account_with_the_most_room_and_its_lane_folder() {
    let fake = Fake::new(vec![lane("b")]);
    let (id, dir) = picked(choose(&fake, &on(&["a", "b"]), &Request::Auto, None));
    assert_eq!((id.as_str(), dir.as_deref()), ("b", Some("/lanes/b/")));
    assert_eq!(fake.opened.load(Ordering::SeqCst), 0);
}

#[test]
fn the_main_login_runs_in_the_default_folder() {
    let fake = Fake::new(vec![]);
    let (id, dir) = picked(choose(&fake, &on(&["a"]), &Request::Auto, Some("/lanes/b")));
    assert_eq!((id.as_str(), dir), ("a", None));
}

#[test]
fn an_account_without_a_lane_gets_one_opened() {
    let fake = Fake::new(vec![]);
    let (id, dir) = picked(choose(
        &fake,
        &on(&["b"]),
        &Request::Named("b@x.com".into()),
        None,
    ));
    assert_eq!((id.as_str(), dir.as_deref()), ("b", Some("/lanes/new-b")));
    assert_eq!(fake.opened.load(Ordering::SeqCst), 1);
}

#[test]
fn an_account_that_is_off_is_refused_and_opens_nothing() {
    let fake = Fake::new(vec![]);
    let Ok(Choice::Refused(refusal)) =
        choose(&fake, &on(&["a"]), &Request::Named("b".into()), None)
    else {
        panic!("not refused");
    };
    assert_eq!(refusal.code(), "switch_off");
    assert_eq!(fake.opened.load(Ordering::SeqCst), 0);
}

#[test]
fn the_op_replies_with_the_account_or_the_refusal() {
    let dir = std::env::temp_dir().join(format!("nl-delegate-claude-op-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let ops = ClaudeDelegate::open(dir.clone());
    assert!(ops.account(&json!({})).is_err());
    ops.set_source(Arc::new(Fake::new(vec![lane("b")])));
    let none = ops.account(&json!({})).unwrap();
    assert_eq!(none["refused"]["code"], "switch_off");
    assert!(none["refused"]["ask"]
        .as_str()
        .unwrap()
        .contains("Settings"));
    let mut store = notchling_engine::settings::Settings::open(&dir.join(SETTINGS_FILE)).unwrap();
    store
        .set("delegateClaudeAccounts", json!(["a", "b"]))
        .unwrap();
    let reply = ops
        .account(&json!({"account": "auto", "config_dir": "/lanes/b"}))
        .unwrap();
    assert_eq!(reply["id"], "a");
    assert!(reply["configDir"].is_null());
    let reply = ops.account(&json!({"config_dir": "/elsewhere"})).unwrap();
    assert_eq!(reply["id"], "b");
    assert_eq!(reply["configDir"], "/lanes/b/");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_finished_job_is_logged_under_its_account_and_noticed_once_a_day() {
    let dir = std::env::temp_dir().join(format!("nl-delegate-claude-done-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let ops = ClaudeDelegate::open(dir.clone());
    let job = json!({"account": "b", "email": "b@x.com", "model": "sonnet", "tokens": 10, "cost_usd": 0.5});
    let day = 1_800_000_000.0;
    let first = ops.done(&job, day).unwrap();
    assert!(first.notice.unwrap().contains("b@x.com"));
    assert!(ops.done(&job, day + 60.0).unwrap().notice.is_none());
    assert!(ops.done(&job, day + 86_400.0).unwrap().notice.is_some());
    let other = json!({"account": "a", "email": "a@x.com", "cost_usd": 1.0});
    assert!(ops.done(&other, day).unwrap().notice.is_some());
    let log = claude_log::load(&claude_log::path(&dir));
    let totals = claude_log::totals(&log, "b");
    assert_eq!((totals.jobs, totals.tokens, totals.cost_usd), (3, 30, 1.5));
    assert_eq!(claude_log::totals(&log, "a").jobs, 1);
    assert!(ops.done(&json!({}), day).is_err());
    let _ = std::fs::remove_dir_all(&dir);
}
