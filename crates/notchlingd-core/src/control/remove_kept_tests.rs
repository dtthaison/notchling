use crate::acting_ops_tests::{app, sessions, setup_in, Setup, PROMPT};
use notchling_engine::control::{FakeLauncher, LaunchOutput, Launcher};
use notchling_engine::sessions::Roots;
use notchling_local_api::{ops, ApiError, ErrorCode};
use serde_json::{json, Value};
use std::path::PathBuf;
use std::sync::Arc;

const KEPT: &str = "kept abcd1234 — its worktree is still at “/work/app/.claude/worktrees/feat-x”\n  The worktree has uncommitted changes. Deleting it would lose them.\n  commit or stash them and run 'claude rm abcd1234' again, or remove the session from 'claude agents' (ctrl+x twice) to discard them\n";

struct Dir(pub PathBuf);

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn rig(tag: &str) -> (Dir, Setup, Arc<FakeLauncher>) {
    let dir = std::env::temp_dir().join(format!("nl-kept-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("lanes.json"), "[]").unwrap();
    let roots = Roots {
        main_dir: dir.join("claude"),
        lanes_file: dir.join("lanes.json"),
    };
    let fake = Arc::new(FakeLauncher::new());
    let launcher: Arc<dyn Launcher> = fake.clone();
    let setup = setup_in(true, PROMPT, sessions(), roots, Some(launcher));
    (Dir(dir), setup, fake)
}

fn remove(s: &Setup) -> Result<Value, ApiError> {
    s.ops
        .call(&app(), ops::SESSION_REMOVE, &json!({"id": "job-a"}))
}

fn field<'a>(e: &'a ApiError, name: &str) -> Option<&'a str> {
    e.data.as_ref()?.get(name)?.as_str()
}

#[test]
fn a_job_claude_keeps_says_why_when_it_exits_non_zero() {
    let (_d, s, fake) = rig("nonzero");
    fake.push_output(Ok(LaunchOutput::failed(1, KEPT)));
    let e = remove(&s).unwrap_err();
    assert_eq!(e.code, ErrorCode::Failed);
    assert_eq!(field(&e, "reason"), Some("kept"));
    assert_eq!(
        field(&e, "worktree"),
        Some("/work/app/.claude/worktrees/feat-x")
    );
    assert_eq!(
        field(&e, "why"),
        Some("The worktree has uncommitted changes. Deleting it would lose them.")
    );
    assert!(e.message.contains("/work/app/.claude/worktrees/feat-x"));
    assert!(e.message.contains("uncommitted changes"));
}

#[test]
fn a_job_claude_keeps_is_not_removed_when_it_exits_zero() {
    let (_d, s, fake) = rig("zero");
    fake.push_output(Ok(LaunchOutput::ok(KEPT)));
    let e = remove(&s).unwrap_err();
    assert_eq!(field(&e, "reason"), Some("kept"));
}

#[test]
fn a_clean_claude_rm_still_removes() {
    let (_d, s, fake) = rig("clean");
    fake.push_output(Ok(LaunchOutput::ok("removed abcd1234\n")));
    assert_eq!(remove(&s), Ok(json!({"removed": true})));
}
