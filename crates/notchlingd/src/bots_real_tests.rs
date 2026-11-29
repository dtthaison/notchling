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
