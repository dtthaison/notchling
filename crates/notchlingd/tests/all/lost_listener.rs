#![cfg(target_os = "macos")]

use crate::lost_descriptors::{answered, within, Root, LONG};
use notchling_local_api::restarts::{Restarts, MOST};
use notchling_notchlingd::daemon::{run, DaemonError, DaemonOptions};
use notchling_notchlingd::layout::Layout;
use notchling_platform::draining::{listener, take_away, At};
use std::sync::mpsc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

const ENDS_WITHIN: Duration = Duration::from_secs(60);

fn now_ms() -> i64 {
    let since = SystemTime::now().duration_since(UNIX_EPOCH).unwrap();
    i64::try_from(since.as_millis()).unwrap()
}

#[test]
fn a_daemon_that_lost_its_listener_while_the_limit_holds_ends_and_says_so() {
    let name = format!("nl-listener-{}", std::process::id());
    let root = Root(std::env::temp_dir().join(name));
    let _ = std::fs::remove_dir_all(&root.0);
    std::fs::create_dir_all(root.0.join("s")).unwrap();
    let socket = root.0.join("s/notchlingd.sock");
    let layout = Layout::resolve(Some(&socket), Some(root.0.as_os_str()), || None).unwrap();
    for _ in 0..MOST {
        assert!(Restarts::beside(&socket).may_end(now_ms(), Duration::ZERO));
    }
    let (ended, end) = mpsc::channel();
    let daemon = std::thread::spawn(move || {
        let _ = ended.send(run(layout, DaemonOptions::default(), &|| false));
    });
    assert!(within(LONG, || answered(&socket)));
    take_away(listener(At::Path(&socket)).unwrap()).unwrap();
    let result = end.recv_timeout(ENDS_WITHIN).unwrap();
    assert!(
        matches!(result, Err(DaemonError::HeardNobody(_))),
        "{result:?}"
    );
    daemon.join().unwrap();
    assert!(!socket.exists(), "a client sees that no daemon runs");
}
