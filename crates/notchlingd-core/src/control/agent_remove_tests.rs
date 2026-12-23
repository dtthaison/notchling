use crate::acting_ops_tests::{app, sessions, setup_in, PROMPT};
use notchling_engine::control::{FakeLauncher, Launcher};
use notchling_engine::sessions::Roots;
use notchling_local_api::{ops, ErrorCode};
use serde_json::json;
use std::path::PathBuf;
use std::sync::Arc;

const ID: &str = "5a1b0001-0000-4000-8000-000000000001";
const DONE: &str = include_str!(
    "../../../engine/tests/fixtures/conformance/notchling/sessions/2026/12/05/5a1b0001-0000-4000-8000-000000000001.jsonl"
);

struct Dir(pub PathBuf);

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn world(tag: &str) -> (Dir, crate::acting_ops_tests::Setup, PathBuf, PathBuf) {
    let root = std::env::temp_dir().join(format!("nl-agent-rm-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let home = root.join("agent");
    let trash = root.join("trash");
    let day = home.join("sessions/2026/12/05");
    std::fs::create_dir_all(&day).unwrap();
    std::fs::write(day.join(format!("{ID}.jsonl")), DONE).unwrap();
    let roots = Roots {
        main_dir: root.join("claude"),
        lanes_file: root.join("lanes.json"),
    };
    let fake = Arc::new(FakeLauncher::new());
    let launcher: Arc<dyn Launcher> = fake;
    let mut s = setup_in(true, PROMPT, sessions(), roots, Some(launcher));
    s.ops.agent_home = Some((home.clone(), trash.clone()));
    (Dir(root), s, home, trash)
}

fn age(home: &std::path::Path) {
    let path = home.join(format!("sessions/2026/12/05/{ID}.jsonl"));
    let old = std::time::SystemTime::now() - std::time::Duration::from_secs(3_600);
    std::fs::File::options()
        .write(true)
        .open(path)
        .unwrap()
        .set_modified(old)
        .unwrap();
}

#[test]
fn session_remove_moves_an_idle_agent_session_to_the_trash() {
    let (_d, s, home, trash) = world("idle");
    age(&home);
    let id = format!("notchling:{ID}");
    let said = s
        .ops
        .call(&app(), ops::SESSION_REMOVE, &json!({"id": id}))
        .unwrap();
    assert_eq!(said, json!({"removed": true}));
    assert!(trash.join(format!("{ID}.jsonl")).is_file());
    assert!(!home
        .join(format!("sessions/2026/12/05/{ID}.jsonl"))
        .exists());
}

#[test]
fn session_remove_refuses_an_agent_session_that_is_still_running() {
    let (_d, s, home, trash) = world("running");
    let id = format!("notchling:{ID}");
    let e = s
        .ops
        .call(&app(), ops::SESSION_REMOVE, &json!({"id": id}))
        .unwrap_err();
    assert_eq!(e.code, ErrorCode::BadRequest);
    assert!(e.message.contains("still running"), "{}", e.message);
    assert!(home
        .join(format!("sessions/2026/12/05/{ID}.jsonl"))
        .exists());
    assert!(!trash.exists());
}

#[test]
fn session_remove_of_an_unknown_agent_session_is_no_session() {
    let (_d, s, _home, _trash) = world("unknown");
    let e = s
        .ops
        .call(
            &app(),
            ops::SESSION_REMOVE,
            &json!({"id": "notchling:nosuch"}),
        )
        .unwrap_err();
    assert_eq!(e.code, ErrorCode::BadRequest);
    assert_eq!(e.message, "No such session.");
}
