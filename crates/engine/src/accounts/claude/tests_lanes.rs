use super::tests_support::*;
use super::*;
use crate::accounts::http::TOKEN_URL;
use crate::control::MoveAllPlan;
use crate::lanes::service_for;
use crate::sessions::fresh::Process;
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

const RUNS: Process = Process::Ours {
    started_ms: None,
    ticks: None,
};
static KEPT: OnceLock<PathBuf> = OnceLock::new();
static LISTED: OnceLock<PathBuf> = OnceLock::new();

fn once_the_record_is_kept(_: u32) -> Process {
    if KEPT.get().is_some_and(|record| record.exists()) {
        return RUNS;
    }
    Process::Gone
}

fn once_the_lane_is_off_the_list(_: u32) -> Process {
    let lanes = LISTED.get().map(std::fs::read_to_string);
    if lanes.is_some_and(|text| text.is_ok_and(|text| text == "[]")) {
        return RUNS;
    }
    Process::Gone
}

fn an_ended_job(w: &World, lane: &crate::lanes::Lane) {
    let folder = format!("home/.claude-lanes/{}", lane.name);
    let state = json!({"state": "stopped", "name": "fix it", "sessionId": "s"});
    let session = json!({"pid": 77, "sessionId": "s", "jobId": "5e55a0de"});
    let record = format!("{folder}/jobs/5e55a0de/state.json");
    w.tmp.write(&record, &state.to_string());
    let running = format!("{folder}/sessions/77.json");
    w.tmp.write(&running, &session.to_string());
}

#[test]
fn a_session_that_starts_while_records_are_kept_keeps_the_lane_and_its_login() {
    let w = world("lane-late-start");
    let lane = w.store.open_lane(&id(2)).unwrap();
    w.answers_profile(2);
    an_ended_job(&w, &lane);
    let kept = w.tmp.path("home/.claude/jobs/5e55a0de/state.json");
    KEPT.set(kept.clone()).unwrap();
    w.store.tell_processes_by(once_the_record_is_kept);
    let refused = w.store.close_lane(&lane.name).unwrap_err();
    assert!(refused.0.contains("fix it"), "{}", refused.0);
    assert!(!refused.0.contains("on disk"), "{}", refused.0);
    assert!(kept.is_file());
    assert_eq!(
        lane_item(&w, &lane)["claudeAiOauth"]["accessToken"],
        "test-access-2-1"
    );
    assert_eq!(w.store.lanes(), vec![lane.clone()]);
    assert!(Path::new(&lane.path).join("sessions/77.json").is_file());
}

#[test]
fn a_lane_folder_that_stays_on_disk_is_reported() {
    let w = world("lane-folder-stays");
    let lane = w.store.open_lane(&id(2)).unwrap();
    w.answers_profile(2);
    an_ended_job(&w, &lane);
    LISTED.set(w.tmp.path("data/lanes.json")).unwrap();
    w.store.tell_processes_by(once_the_lane_is_off_the_list);
    let told = w.store.close_lane(&lane.name).unwrap_err();
    assert!(told.0.contains("stays on disk"), "{}", told.0);
    assert!(told.0.contains("fix it"), "{}", told.0);
    assert!(w.store.lanes().is_empty());
    assert!(Path::new(&lane.path).exists());
}

fn lane_item(w: &World, lane: &crate::lanes::Lane) -> Value {
    let service = service_for(&lane.path).unwrap();
    serde_json::from_str(&w.chain.get(&service, "me").unwrap_or_default()).unwrap_or(Value::Null)
}

fn world(tag: &str) -> World {
    let w = World::new(tag);
    w.signed_in(1, 1);
    w.answers_profile(1);
    w.saved(2, 1, LATER);
    w.saved(3, 1, LATER);
    w.tmp.write("home/.claude/settings.json", "{}");
    w
}

#[test]
fn a_lane_gets_the_saved_login_in_its_own_item() {
    let w = world("lane-open");
    let lane = w.store.open_lane(&id(2)).unwrap();
    assert_eq!(lane.name, "user2");
    assert_eq!(
        lane.path,
        w.tmp.path("home/.claude-lanes/user2").to_string_lossy()
    );
    assert_eq!(
        lane_item(&w, &lane)["claudeAiOauth"]["accessToken"],
        "test-access-2-1"
    );
    let config =
        std::fs::read_to_string(std::path::Path::new(&lane.path).join(".claude.json")).unwrap();
    assert!(
        config.contains(&email(2)) && config.contains("\"cost\": 1.50"),
        "{config}"
    );
    assert_eq!(w.store.lanes(), vec![lane.clone()]);
    assert_eq!(w.store.open_lane(&id(2)).unwrap(), lane);
    let e = w.store.open_lane(&id(1)).unwrap_err();
    assert_eq!(
        e.0,
        "That account is the main login. Open Claude Code as usual for it."
    );
    assert_eq!(w.store.lanes().len(), 1);
}

#[test]
fn an_expired_saved_login_is_renewed_before_a_lane_gets_it_and_a_refused_one_stops_it() {
    let w = world("lane-renew");
    w.saved(2, 1, NOW - 1);
    w.http.answer(TOKEN_URL, 200, r#"{"access_token":"test-access-2-2","refresh_token":"test-refresh-2-2","expires_in":3600}"#);
    let lane = w.store.open_lane(&id(2)).unwrap();
    assert_eq!(
        lane_item(&w, &lane)["claudeAiOauth"]["accessToken"],
        "test-access-2-2"
    );
    w.saved(3, 1, NOW - 1);
    w.http.answer(TOKEN_URL, 401, "{}");
    let e = w.store.open_lane(&id(3)).unwrap_err();
    assert!(e.0.contains("signed out"), "{e}");
    assert_eq!(w.store.lanes().len(), 1);
}

#[test]
fn switching_a_lane_gives_the_renewed_login_back_first() {
    let w = world("lane-switch");
    let lane = w.store.open_lane(&id(2)).unwrap();
    let service = service_for(&lane.path).unwrap();
    w.chain.put(
        &service,
        "me",
        &json!({"claudeAiOauth": oauth(2, 2, LATER), "mcpOAuth": {"m": 1}}).to_string(),
    );
    w.answers_profile(2);
    let switched = w.store.switch_lane(&lane.name, &id(3)).unwrap();
    assert_eq!(switched.account_id, id(3));
    assert_eq!(switched.email, email(3));
    assert_eq!(
        w.saved_item(2)["claudeAiOauth"]["refreshToken"],
        "test-refresh-2-2"
    );
    let item = lane_item(&w, &lane);
    assert_eq!(item["claudeAiOauth"]["accessToken"], "test-access-3-1");
    assert_eq!(
        item["mcpOAuth"],
        json!({"m": 1}),
        "the rest of the item stays"
    );
    let config =
        std::fs::read_to_string(std::path::Path::new(&lane.path).join(".claude.json")).unwrap();
    assert!(config.contains(&email(3)));
    assert_eq!(w.store.lanes()[0].account_id, id(3));
}

#[test]
fn a_lane_login_that_the_profile_says_is_another_account_never_goes_back() {
    let w = world("lane-return-other");
    let lane = w.store.open_lane(&id(2)).unwrap();
    let service = service_for(&lane.path).unwrap();
    w.chain.put(
        &service,
        "me",
        &json!({"claudeAiOauth": oauth(2, 2, LATER)}).to_string(),
    );
    w.answers_profile(3);
    assert!(w.store.close_lane(&lane.name).is_err());
    assert_eq!(
        w.saved_item(2)["claudeAiOauth"]["refreshToken"],
        "test-refresh-2-1"
    );
}

#[test]
fn one_account_is_live_in_one_place() {
    let w = world("lane-one-place");
    let two = w.store.open_lane(&id(2)).unwrap();
    let three = w.store.open_lane(&id(3)).unwrap();
    for target in [id(1), id(3)] {
        let e = w.store.switch_lane(&two.name, &target).unwrap_err();
        assert_eq!(
            e.0,
            "That account is already in use in the main login or another lane."
        );
    }
    assert!(
        w.store.switch_to(&id(3)).is_err(),
        "the main login can't take a lane's account"
    );
    assert_eq!(
        lane_item(&w, &three)["claudeAiOauth"]["accessToken"],
        "test-access-3-1"
    );
}

#[test]
fn closing_a_lane_returns_its_login_and_removes_its_item_and_folder() {
    let w = world("lane-close");
    let lane = w.store.open_lane(&id(2)).unwrap();
    let service = service_for(&lane.path).unwrap();
    w.chain.put(
        &service,
        "me",
        &json!({"claudeAiOauth": oauth(2, 3, LATER)}).to_string(),
    );
    w.answers_profile(2);
    assert!(w.store.close_lane(&lane.name).unwrap());
    assert_eq!(
        w.saved_item(2)["claudeAiOauth"]["refreshToken"],
        "test-refresh-2-3"
    );
    assert!(w.chain.get(&service, "me").is_none());
    assert!(!std::path::Path::new(&lane.path).exists());
    assert!(w.store.lanes().is_empty());
    assert!(
        w.tmp.path("home/.claude/settings.json").exists(),
        "the shared file stays"
    );
    assert!(!w.store.close_lane(&lane.name).unwrap());
    assert_eq!(w.token_requests(), 0, "a lane's login is never renewed");
}

#[test]
fn move_all_closes_the_lane_then_switches_the_main_login() {
    let w = world("lane-move-all");
    let lane = w.store.open_lane(&id(2)).unwrap();
    let plan = MoveAllPlan::make(&[], &w.store.lanes(), Some(&id(1)), Some(&id(2)));
    assert_eq!(plan.close_lane.as_deref(), Some(lane.name.as_str()));
    let done = w.store.move_all_accounts(&plan);
    assert_eq!(done.errors, Vec::<String>::new());
    assert_eq!(done.closed_lane, Some(lane.name));
    assert_eq!(done.switched_to, Some(id(2)));
    assert_eq!(
        w.live_item()["claudeAiOauth"]["accessToken"],
        "test-access-2-1"
    );
    assert!(w.config_text().contains(&email(2)));
    assert!(w.store.lanes().is_empty());
}

#[test]
fn a_session_running_again_in_a_closed_lane_keeps_its_folder() {
    let w = world("lane-live-again");
    let lane = w.store.open_lane(&id(2)).unwrap();
    w.store.env().lanes.save(&[]).unwrap();
    let here = std::path::Path::new(&lane.path);
    let pid = std::process::id();
    for (file, text) in [
        (
            here.join("jobs/5e55a0de/state.json"),
            json!({"state": "stopped", "name": "fix it"}),
        ),
        (
            here.join(format!("sessions/{pid}.json")),
            json!({"pid": pid, "sessionId": "s", "jobId": "5e55a0de"}),
        ),
    ] {
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(file, text.to_string()).unwrap();
    }
    let stopped = ["5e55a0de".to_string()];
    let refused = w.store.clear_lane_folder(&lane, &stopped, &[]).unwrap_err();
    assert!(refused.0.contains("fix it"), "{}", refused.0);
    assert!(refused.0.contains(&lane.path), "{}", refused.0);
    assert!(!refused.0.contains("Move or stop"), "{}", refused.0);
    assert!(here.join("jobs/5e55a0de/state.json").is_file());
    w.store
        .clear_lane_folder(&lane, &stopped, &stopped)
        .unwrap();
    assert!(!here.exists());
}

#[test]
fn a_lane_opened_switched_and_closed_pushes_lane_changed() {
    let w = world("lane-events");
    let lane = w.store.open_lane(&id(2)).unwrap();
    w.store.switch_lane(&lane.name, &id(3)).unwrap();
    w.store.close_lane(&lane.name).unwrap();
    let changes = of(&w.sink, "lane.changed");
    let actions: Vec<_> = changes.iter().filter_map(|e| text(e, "action")).collect();
    assert_eq!(actions, ["created", "switched", "removed"]);
    assert!(changes
        .iter()
        .all(|e| text(e, "lane").as_deref() == Some(lane.name.as_str())));
    assert_eq!(text(&changes[1], "account"), Some(id(3)));
}

#[test]
fn move_all_pushes_a_move_all_switch() {
    let w = world("lane-move-all-event");
    w.store.sync().unwrap();
    let plan = MoveAllPlan::make(&[], &w.store.lanes(), Some(&id(1)), Some(&id(2)));
    w.store.move_all_accounts(&plan);
    let last = switched(&w.sink).pop().unwrap();
    assert_eq!(text(&last, "cause").as_deref(), Some("move_all"));
    assert_eq!(text(&last, "to"), Some(id(2)));
}

#[test]
fn an_expired_lane_login_that_is_newer_than_the_saved_one_is_kept_and_tried_first() {
    let w = world("lane-return-expired-newer");
    let lane = w.store.open_lane(&id(2)).unwrap();
    let service = service_for(&lane.path).unwrap();
    w.chain.put(
        &service,
        "me",
        &json!({"claudeAiOauth": oauth(2, 3, LATER + 1000)}).to_string(),
    );
    w.clock
        .store(LATER + 2000, std::sync::atomic::Ordering::SeqCst);
    assert!(w.store.close_lane(&lane.name).unwrap());
    assert_eq!(
        w.saved_item(2)["claudeAiOauth"]["refreshToken"],
        "test-refresh-2-1",
        "nobody proved whose the newer one is"
    );
    w.http.answer(TOKEN_URL, 200, r#"{"access_token":"test-access-2-4","refresh_token":"test-refresh-2-4","expires_in":3600}"#);
    w.http
        .always(PROFILE_URL, "test-access-2-4", 200, &profile_body(2));
    let read = w.store.usage_token(&id(2)).unwrap().unwrap();
    assert_eq!(read.secret.expose(), "test-access-2-4");
    assert_eq!(w.token_requests(), 1, "only the newer one is renewed");
    assert_eq!(
        w.saved_item(2)["claudeAiOauth"]["refreshToken"],
        "test-refresh-2-4"
    );
}

#[test]
fn an_expired_lane_login_that_is_not_newer_never_overwrites_the_saved_one_and_the_lane_still_closes(
) {
    let w = world("lane-return-expired");
    let lane = w.store.open_lane(&id(2)).unwrap();
    let service = service_for(&lane.path).unwrap();
    w.chain.put(
        &service,
        "me",
        &json!({"claudeAiOauth": oauth(2, 2, NOW - 1)}).to_string(),
    );
    assert!(!w.store.sync_lane_login(&id(2)).unwrap());
    assert_eq!(
        w.saved_item(2)["claudeAiOauth"]["refreshToken"],
        "test-refresh-2-1"
    );
    assert!(w.store.close_lane(&lane.name).unwrap());
    assert_eq!(
        w.saved_item(2)["claudeAiOauth"]["refreshToken"],
        "test-refresh-2-1"
    );
    assert!(w.store.lanes().is_empty());
}

#[test]
fn a_temporary_lane_is_marked_in_the_lanes_file_and_only_it_closes_that_way() {
    let w = world("temporary");
    let mine = w.store.open_lane(&id(2)).unwrap();
    assert!(!mine.temporary);
    assert_eq!(w.store.open_temporary_lane(&id(2)).unwrap(), mine);
    assert!(!w.store.close_temporary_lane(&mine.name).unwrap());
    assert!(w.store.lanes().iter().any(|l| l.name == mine.name));
    let temp = w.store.open_temporary_lane(&id(3)).unwrap();
    assert!(temp.temporary);
    let saved = w.store.lanes();
    assert!(saved.iter().any(|l| l.name == temp.name && l.temporary));
    assert!(w.store.close_temporary_lane(&temp.name).unwrap());
    assert!(!w.store.lanes().iter().any(|l| l.name == temp.name));
}

#[test]
fn switching_a_temporary_lane_makes_it_an_ordinary_lane() {
    let w = world("temporary-switch");
    let temp = w.store.open_temporary_lane(&id(2)).unwrap();
    let switched = w.store.switch_lane(&temp.name, &id(3)).unwrap();
    assert!(!switched.temporary);
    assert!(!w.store.close_temporary_lane(&temp.name).unwrap());
}

#[test]
fn a_limit_switch_keeps_a_temporary_lane_temporary() {
    let w = world("temporary-limit-switch");
    let temp = w.store.open_temporary_lane(&id(2)).unwrap();
    let switched = w.store.switch_lane_for_limit(&temp.name, &id(3)).unwrap();
    assert!(switched.temporary);
    assert_eq!(switched.account_id, id(3));
    assert!(w
        .store
        .lanes()
        .iter()
        .any(|l| l.name == temp.name && l.temporary));
    assert!(w.store.close_temporary_lane(&temp.name).unwrap());
    let other = world("ordinary-limit-switch");
    let mine = other.store.open_lane(&id(2)).unwrap();
    let switched = other
        .store
        .switch_lane_for_limit(&mine.name, &id(3))
        .unwrap();
    assert!(!switched.temporary);
}

#[test]
fn an_old_jobs_lane_is_marked_temporary_only_while_its_account_holds_it() {
    let w = world("temporary-mark");
    let lane = w.store.open_lane(&id(2)).unwrap();
    assert!(!w.store.mark_lane_temporary(&lane.name, &id(3)).unwrap());
    assert!(!w.store.mark_lane_temporary("no-such-lane", &id(2)).unwrap());
    assert!(!w.store.lanes()[0].temporary);
    assert!(w.store.mark_lane_temporary(&lane.name, &id(2)).unwrap());
    assert!(w.store.lanes()[0].temporary);
    assert!(!w.store.mark_lane_temporary(&lane.name, &id(2)).unwrap());
}
