use super::*;
use crate::acting_ops_tests::FakeRoom;
use crate::cluster_dispatch_delegate::DelegateRunner;
use serde_json::json;

#[test]
fn closing_the_daemon_stops_the_builder_of_checks() {
    let root = std::env::temp_dir().join(format!("nl-wiring-stop-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let layout = Layout::resolve(None, Some(root.as_os_str()), || None).unwrap();
    assert!(layout.fixture);
    let sessions = Arc::new(Mutex::new(json!([])));
    let wired = Wired::build(&layout, sessions, Arc::new(FakeRoom::default()), (0, 0));
    let checks = wired.checks_for(&layout);
    let builder = wired.checks_builder.get().expect("a builder").clone();
    assert!(!builder.stopped());
    wired.close();
    assert!(builder.stopped());
    drop(checks);
    drop(wired);
    let _ = std::fs::remove_dir_all(&root);
}
