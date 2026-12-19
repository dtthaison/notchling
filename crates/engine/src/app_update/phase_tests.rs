use super::phase::{button_of, failure_of, install_gate, Button, Event, Gate, Phase, Stage};
use std::path::PathBuf;

#[test]
fn the_daemon_status_drives_the_button_and_installing_keeps_progress() {
    let installing = Phase::Installing {
        from: "2.9.0".into(),
        to: "2.10.0".into(),
    };
    let status = serde_json::json!({ "phase": installing });
    let progress = Button::Progress {
        version: "2.10.0".into(),
    };
    assert_eq!(button_of(&status), progress);
    let ready = Phase::Ready {
        version: "2.10.0".into(),
        path: PathBuf::from("Notchling.app"),
    };
    let update = Button::Update {
        version: "2.10.0".into(),
    };
    assert_eq!(button_of(&serde_json::json!({ "phase": ready })), update);
    let failed = Phase::Failed {
        version: "2.10.0".into(),
        stage: Stage::Install,
        why: "no answer".into(),
    };
    let status = serde_json::json!({ "phase": failed });
    assert_eq!(button_of(&status), update);
    assert_eq!(failure_of(&status).as_deref(), Some("no answer"));
    let download = Phase::Failed {
        version: "2.10.0".into(),
        stage: Stage::Download,
        why: "404".into(),
    };
    let status = serde_json::json!({ "phase": download });
    assert_eq!(button_of(&status), Button::Hidden);
    assert_eq!(failure_of(&status), None);
    assert_eq!(button_of(&serde_json::json!({})), Button::Hidden);
    assert_eq!(failure_of(&serde_json::json!({})), None);
}

const V: &str = "2.10.0";

fn found(v: &str) -> Event {
    Event::Found {
        version: v.to_string(),
    }
}

fn app() -> PathBuf {
    PathBuf::from("updates").join(V).join("Notchling.app")
}

fn downloading() -> Phase {
    let available = Phase::Idle.step(found(V));
    available.step(Event::DownloadStarted)
}

fn ready() -> Phase {
    let path = app();
    let version = V.to_string();
    Phase::Ready { version, path }
}

fn done() -> Event {
    let path = app();
    let version = V.to_string();
    Event::Downloaded { version, path }
}

#[test]
fn a_found_release_downloads_then_is_ready_then_installs() {
    let available = Phase::Idle.step(found(V));
    assert_eq!(available.wants_download(true), Some(V));
    assert_eq!(available.wants_download(false), None);
    assert_eq!(available.button(), Button::Hidden);
    let busy = downloading();
    let progress = Button::Progress { version: V.into() };
    assert_eq!(busy.button(), progress);
    let phase = busy.step(done());
    assert_eq!(phase, ready());
    assert_eq!(phase.button(), Button::Update { version: V.into() });
    let from = "2.9.0".to_string();
    let phase = phase.step(Event::InstallStarted { from });
    let to = V.to_string();
    let from = "2.9.0".to_string();
    assert_eq!(phase, Phase::Installing { from, to });
    let why = "no answer".to_string();
    let failed = phase.step(Event::InstallFailed { why });
    assert!(matches!(failed, Phase::Failed { .. }));
    assert_eq!(failed.version(), Some(V));
    assert_eq!(failed.button(), Button::Hidden);
}

#[test]
fn a_failed_download_can_start_again_and_a_stale_result_is_ignored() {
    let why = "bad sum".to_string();
    let failed = downloading().step(Event::DownloadFailed { why });
    let Phase::Failed { stage, .. } = &failed else {
        panic!("{failed:?}");
    };
    assert_eq!(*stage, Stage::Download);
    assert_eq!(failed.version(), Some(V));
    assert_eq!(failed.wants_download(true), None);
    let again = failed.step(Event::DownloadStarted);
    assert_eq!(again, downloading());
    let path = app();
    let version = "2.8.0".to_string();
    let stale = downloading().step(Event::Downloaded { version, path });
    assert_eq!(stale, downloading());
    let from = "1".to_string();
    let idle = Phase::Idle.step(Event::InstallStarted { from });
    assert_eq!(idle, Phase::Idle);
}

#[test]
fn checks_do_not_disturb_work_in_progress_and_a_newer_release_replaces_ready() {
    assert_eq!(downloading().step(Event::UpToDate), downloading());
    assert_eq!(downloading().step(found("2.11.0")), downloading());
    assert_eq!(ready().step(found(V)), ready());
    let newer = Phase::Available {
        version: "2.11.0".into(),
    };
    assert_eq!(ready().step(found("2.11.0")), newer);
    assert_eq!(ready().step(Event::UpToDate), Phase::Idle);
}

#[test]
fn the_install_waits_for_held_messages() {
    assert_eq!(install_gate(0), Gate::Go);
    assert_eq!(install_gate(2), Gate::WaitForHeld(2));
}

#[test]
fn the_phase_serializes_with_a_state_word() {
    let json = serde_json::to_value(ready()).unwrap();
    assert_eq!(json["state"], "ready");
    assert_eq!(json["version"], V);
    let idle = serde_json::to_value(Phase::Idle).unwrap();
    assert_eq!(idle["state"], "idle");
}
