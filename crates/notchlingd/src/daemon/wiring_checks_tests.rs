use super::*;
use crate::acting_ops_tests::FakeRoom;
use crate::daemon::FirstScan;
use notchling_work::checks::pids::Pids;
use serde_json::json;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use std::time::Duration;

#[test]
fn checks_ask_the_daemons_own_list_who_is_in_a_folder() {
    let root = std::env::temp_dir().join(format!("nl-wiring-checks-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let layout = Layout::resolve(None, Some(root.as_os_str()), || None).unwrap();
    let sessions = Arc::new(Mutex::new(json!([])));
    let room = Arc::new(FakeRoom::default());
    let wired = Wired::build(&layout, sessions.clone(), room, (0, 0));
    let asked = Arc::new(AtomicBool::new(false));
    let note = asked.clone();
    let nobody = Pids::of(move || {
        note.store(true, Ordering::SeqCst);
        Vec::new()
    });
    assert!(wired.programs.set(nobody).is_ok());
    let _ops = wired.ops(&layout, sessions, FirstScan::open(), Duration::ZERO);
    let checks = wired.checks.get().expect("checks are wired");
    let programs = checks.programs().expect("the list is linked");
    asked.store(false, Ordering::SeqCst);
    assert!(programs.in_folder(&root));
    assert_eq!(asked.load(Ordering::SeqCst), cfg!(unix));
    let _ = std::fs::remove_dir_all(&root);
}
