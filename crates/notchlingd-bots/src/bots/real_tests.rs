use super::*;
use notchling_engine::delegate::quota::{Pool, Quota};
use std::sync::atomic::{AtomicU32, Ordering};

static COUNTER: AtomicU32 = AtomicU32::new(0);

fn temp_dir() -> PathBuf {
    let n = COUNTER.fetch_add(1, Ordering::SeqCst);
    let dir = std::env::temp_dir().join(format!("nl-real-limits-{}-{n}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("temp dir");
    dir
}

#[test]
fn an_antigravity_without_a_quota_file_has_no_reading_so_it_is_not_usable() {
    let dir = temp_dir();
    assert!(file_reading(&dir, Tool::Agy, 100.0).is_none());
    let saved = Quota {
        fetched: 100.0,
        signed_in: true,
        reached: None,
        pools: vec![Pool {
            name: "p".into(),
            windows: Vec::new(),
        }],
    };
    quota::save(&dir, "antigravity", &saved);
    let reading = file_reading(&dir, Tool::Agy, 110.0).expect("a reading");
    assert!(reading.usable);
    let _ = std::fs::remove_dir_all(&dir);
}

fn stale_agy_dir() -> PathBuf {
    let dir = temp_dir();
    let saved = Quota {
        fetched: 100.0,
        signed_in: true,
        reached: None,
        pools: vec![Pool {
            name: "p".into(),
            windows: Vec::new(),
        }],
    };
    quota::save(&dir, "antigravity", &saved);
    dir
}

#[test]
fn old_antigravity_numbers_are_not_usable_for_a_bot() {
    let dir = stale_agy_dir();
    let old = 100.0 + quota::MAX_AGE_SECS + 1.0;
    let reading = file_reading(&dir, Tool::Agy, old).expect("a reading");
    assert!(!reading.usable);
    let fresh = file_reading(&dir, Tool::Agy, 110.0).expect("a reading");
    assert!(fresh.usable);
    let ready = quota::readiness(quota::load(&dir, Tool::Agy).as_ref(), Tool::Agy, old);
    assert!(ready.usable, "delegation still fails open");
    let _ = std::fs::remove_dir_all(&dir);
}

struct StaleAgy(PathBuf);

impl LimitsGate for StaleAgy {
    fn reading(&self, tool: &str) -> Option<Reading> {
        file_reading(
            &self.0,
            Tool::from_name(tool)?,
            100.0 + quota::MAX_AGE_SECS + 1.0,
        )
    }
}

#[test]
fn the_build_budget_reads_old_antigravity_numbers_as_full() {
    use crate::bots_build_ports::{Budget, BudgetRequest, BuildItem, ModelPick};
    let dir = stale_agy_dir();
    let budget = crate::bots_build_budget_real::RealBudget::new(Arc::new(StaleAgy(dir.clone())));
    let got = budget
        .budget(BudgetRequest {
            item: BuildItem {
                organization: "o".into(),
                project: "p".into(),
                item: "i".into(),
                run: None,
            },
            pick: ModelPick {
                tool: "antigravity".into(),
                model: "m".into(),
                effort: "high".into(),
            },
            now_ms: 0,
        })
        .expect("a budget");
    assert_eq!((got.five_hour_share, got.week_share), (1.0, 1.0));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn setup_notices_are_one_a_day_and_say_what_to_fix() {
    let gh = setup_item(Setup::NoGh, 7, 1);
    let pick = setup_item(Setup::NoPick, 7, 1);
    assert_eq!(gh.id, "bot-setup:gh:7");
    assert_eq!(pick.id, "bot-setup:pick:7");
    assert_ne!(gh.title, pick.title);
    assert!(gh.title.contains("gh"));
    assert!(pick.detail.contains("Antigravity"));
    let auth = setup_item(Setup::NoAuth, 7, 1);
    let repo = setup_item(Setup::NoRepo, 7, 1);
    assert_eq!(auth.id, "bot-setup:auth:7");
    assert_eq!(repo.id, "bot-setup:repo:7");
    assert!(auth.detail.contains("gh auth login"));
    assert!(repo.detail.contains("Set Repository"));
}

#[test]
fn the_limit_notice_is_one_a_day_whatever_the_reset_time() {
    let a = limit_item("agy", 7, 1_000, 1);
    let b = limit_item("agy", 7, 900_000, 2);
    assert_eq!(a.id, b.id);
    assert_ne!(a.id, limit_item("agy", 8, 1_000, 1).id);
}

#[test]
fn a_grant_notice_names_the_bot_and_the_project_and_has_a_stage() {
    let soon = grant_item("reviewer", "acme/app", "c1", false, 5);
    let today = grant_item("reviewer", "acme/app", "c1", true, 5);
    assert_ne!(soon.id, today.id);
    assert!(soon.title.contains("two days"));
    assert!(today.title.contains("today"));
    assert!(today.detail.contains("reviewer") && today.detail.contains("acme/app"));
    assert_eq!(soon.actions.len(), 1);
}

fn agy_dir_with(windows: Vec<quota::Window>, fetched: f64) -> PathBuf {
    let dir = temp_dir();
    let saved = Quota {
        fetched,
        signed_in: true,
        reached: None,
        pools: vec![Pool {
            name: "p".into(),
            windows,
        }],
    };
    quota::save(&dir, "antigravity", &saved);
    dir
}

fn window(label: &str, percent: f64, projected: bool) -> quota::Window {
    quota::Window {
        projected,
        label: label.into(),
        percent,
        resets_at: Some(5000.0),
    }
}

#[test]
fn a_bot_never_counts_on_an_estimated_window() {
    let dir = agy_dir_with(vec![window("Week", 0.0, true)], 100.0);
    let reading = file_reading(&dir, Tool::Agy, 110.0).expect("a reading");
    assert!(!reading.usable, "only an estimate is left");
    let _ = std::fs::remove_dir_all(&dir);

    let dir = agy_dir_with(
        vec![window("Week", 0.0, true), window("5h", 60.0, false)],
        100.0,
    );
    let reading = file_reading(&dir, Tool::Agy, 110.0).expect("a reading");
    assert!(reading.usable);
    assert_eq!(reading.weekly, None);
    assert_eq!(reading.five_hour, Some(60.0));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn the_budget_card_is_one_per_project_and_window_and_names_the_reset() {
    let a = budget_item("acme/app", 1_798_070_400, 1);
    let b = budget_item("acme/app", 1_798_070_400, 2);
    assert_eq!(a.id, b.id);
    assert_ne!(a.id, budget_item("acme/app", 1_798_675_200, 1).id);
    assert_ne!(a.id, budget_item("acme/other", 1_798_070_400, 1).id);
    assert!(a.title.contains("acme/app"));
    assert!(a.detail.contains("00:00 UTC"), "{}", a.detail);
    assert_eq!(a.expires_ms, Some(1_798_070_400_000));
}

#[test]
fn the_review_failed_notice_is_one_per_project_and_redacts_secrets_and_paths() {
    let key = concat!("sk", "-proj-0123456789abcdefgh");
    let item = review_failed_item(
        "acme/app",
        &format!("bad {key} for carol@private.example.com in /Users/carol/log"),
        3,
        10,
    );
    assert_eq!(item.id, "bot-review-failed:acme/app");
    assert!(item.title.contains("acme/app"), "{}", item.title);
    assert!(item.detail.contains('3'), "{}", item.detail);
    assert!(!item.detail.contains("0123456789"), "{}", item.detail);
    assert!(!item.detail.contains("carol"), "{}", item.detail);
    assert!(!item.detail.contains("/Users"), "{}", item.detail);
}

#[test]
fn review_failed_notice_reappears_after_being_closed() {
    let dir = temp_dir();
    let inbox = InboxOps::new(
        dir.clone(),
        Arc::new(crate::acting_ops_tests::FakeRoom::default()),
    );
    let setup = InboxSetup::new(inbox.clone());
    setup.repeated_failure("acme/app", "GitHub refused the App's login.", 3);
    let id = "bot-review-failed:acme/app";
    assert_eq!(inbox.own_item(id).map(|i| i.state), Some(State::Open));
    inbox.resolve(id, State::Answered, Some(ActionId::Done), Some("user"));
    assert_eq!(inbox.own_item(id).map(|i| i.state), Some(State::Answered));
    setup.repeated_failure("acme/app", "GitHub can't be reached.", 3);
    let reopened = inbox.own_item(id).expect("notice should reopen");
    assert_eq!(reopened.state, State::Open);
    assert!(
        reopened.detail.contains("can't be reached"),
        "{}",
        reopened.detail
    );
    setup.clear_failures("acme/app");
    assert!(inbox.own_item(id).is_none());
    inbox.close();
    let _ = std::fs::remove_dir_all(&dir);
}
