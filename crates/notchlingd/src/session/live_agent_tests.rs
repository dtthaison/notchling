use crate::session_asks::TargetState;
use crate::session_live::agent_target;
use notchling_engine::tools::notchling_agent::lease::{lock_path, render, start_of, Holder};
use std::path::{Path, PathBuf};

const IDLE: &str = "5a1b0001-0000-4000-8000-000000000001";
const ASKED: &str = "5a1b0002-0000-4000-8000-000000000002";
const IDLE_TEXT: &str = include_str!(
    "../../../engine/tests/fixtures/conformance/notchling/sessions/2026/12/05/5a1b0001-0000-4000-8000-000000000001.jsonl"
);
const ASKED_TEXT: &str = include_str!(
    "../../../engine/tests/fixtures/conformance/notchling/sessions/2026/12/05/5a1b0002-0000-4000-8000-000000000002.jsonl"
);
const LATER: i64 = 4_000_000_000_000;

struct Home(PathBuf);

impl Drop for Home {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn home(tag: &str, day: &str) -> Home {
    let root = std::env::temp_dir().join(format!("nl-agent-target-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let dir = root.join("sessions").join(day);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join(format!("{IDLE}.jsonl")), IDLE_TEXT).unwrap();
    std::fs::write(dir.join(format!("{ASKED}.jsonl")), ASKED_TEXT).unwrap();
    Home(root)
}

fn hold(home: &Path, id: &str) -> u32 {
    let pid = std::process::id();
    let holder = Holder {
        pid,
        start: start_of(pid).unwrap_or(0),
    };
    let lock = lock_path(home, id);
    std::fs::create_dir_all(lock.parent().unwrap()).unwrap();
    std::fs::write(lock, render(holder)).unwrap();
    pid
}

#[test]
fn a_repl_idle_at_its_prompt_with_a_live_lock_is_running() {
    let h = home("lock", "2026/12/05");
    let pid = hold(&h.0, IDLE);
    let alive = move |p: u32| p == pid;
    let target = agent_target(&h.0, &format!("notchling:{IDLE}"), LATER, &alive).unwrap();
    assert_eq!(target.state, TargetState::Running);
    assert_eq!(target.tool, "notchling");
    assert_eq!(target.folder, "/work/demo");
}

#[test]
fn a_session_that_ended_asking_with_no_lock_is_removable() {
    let h = home("asked", "2026/12/05");
    let target = agent_target(&h.0, &format!("notchling:{ASKED}"), LATER, &|_| false).unwrap();
    assert_eq!(target.state, TargetState::Ended);
}

#[test]
fn a_session_older_than_the_list_window_is_still_found() {
    let h = home("old", "2025/01/02");
    let target = agent_target(&h.0, &format!("notchling:{IDLE}"), LATER, &|_| false).unwrap();
    assert_eq!(target.state, TargetState::Ended);
    assert_eq!(target.id, format!("notchling:{IDLE}"));
    assert!(agent_target(&h.0, "notchling:nosuch", LATER, &|_| false).is_none());
}

#[test]
fn a_hosted_session_is_running_and_an_idle_one_is_ended_only_for_remove() {
    use crate::agent_runner::tests::{rig, work, A};
    let r = rig(true, false);
    let id = format!("notchling:{A}");
    assert_eq!(crate::session_live::hosted_state(None, &id, false), None);
    assert_eq!(
        crate::session_live::hosted_state(Some(&r.hosts), &id, true),
        None
    );
    r.hosts.open(A).unwrap();
    for removing in [false, true] {
        let state = crate::session_live::hosted_state(Some(&r.hosts), &id, removing);
        let want = if removing {
            TargetState::Ended
        } else {
            TargetState::Running
        };
        assert_eq!(state, Some(want), "removing {removing}");
    }
    work(&r, A);
    for removing in [false, true] {
        assert_eq!(
            crate::session_live::hosted_state(Some(&r.hosts), &id, removing),
            Some(TargetState::Running)
        );
    }
}

#[test]
fn a_hosted_session_whose_host_is_gone_is_ended_at_once_and_not_for_two_minutes() {
    use crate::agent_runner::tests::rig;
    let r = rig(true, false);
    let home = r.dir.0.join("agent");
    let id = format!("notchling:{}", crate::agent_runner::tests::A);
    let alive = |_: u32| false;
    for removing in [false, true] {
        assert_eq!(
            crate::session_live::hosted_override(Some(&r.hosts), &home, &id, removing, &alive),
            Some(TargetState::Ended),
            "removing {removing}"
        );
    }
    assert_eq!(
        crate::session_live::hosted_override(None, &home, &id, false, &alive),
        None
    );
    assert_eq!(
        crate::session_live::hosted_override(
            Some(&r.hosts),
            &home,
            "notchling:nope",
            false,
            &alive
        ),
        None
    );
}
