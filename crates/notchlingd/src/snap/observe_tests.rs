use super::{git_locked, main_ids, modified_ms, observe, GitLooks, Known, Probes};
use crate::limits_ops_tests::TempDir;
use notchling_cluster::snapshot::SessionState;
use notchling_engine::sessions::{Agent, AgentGroup, AgentTarget};
use serde_json::json;
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::Path;
use std::time::{Duration, SystemTime};

fn agent(id: &str, group: AgentGroup) -> Agent {
    Agent {
        id: id.to_string(),
        name: id.to_string(),
        project: "repo".to_string(),
        cwd: format!("/work/{id}"),
        group,
        label: "x".to_string(),
        detail: None,
        since_ms: 1,
        target: AgentTarget::Job("ab12cd34".to_string()),
        suggested_reply: None,
        transcript_path: Some(format!("/t/{id}.jsonl")),
        host: "Background".to_string(),
        headless: false,
        config_dir: None,
        command: None,
        resume_session_id: None,
        at_prompt: false,
        node: None,
        worktree_path: None,
        blocker: None,
    }
}

fn ids(names: &[&str]) -> BTreeSet<String> {
    names.iter().map(|n| n.to_string()).collect()
}

fn seen(
    rows: &[Agent],
    main: &[&str],
    known: &mut BTreeMap<String, Known>,
    locked: &[&str],
) -> notchling_cluster::snapshot::Observed {
    let locked: Vec<String> = locked.iter().map(|l| l.to_string()).collect();
    let probes = Probes {
        locked: &|path: &Path| locked.iter().any(|l| path == Path::new(l)),
        written: &|path: &Path| Some(path.as_os_str().len() as i64),
    };
    observe(rows, &ids(main), known, 1_000, &probes)
}

#[test]
fn states_follow_the_session_list() {
    let rows = [
        agent("a", AgentGroup::Working),
        agent("b", AgentGroup::Completed),
        agent("d", AgentGroup::NeedsInput),
    ];
    let mut known = BTreeMap::new();
    let now = seen(&rows, &["a", "b", "c", "d"], &mut known, &[]);
    assert_eq!(now.now_ms, 1_000);
    assert_eq!(now.session_state["a"], SessionState::Working);
    assert_eq!(now.session_state["b"], SessionState::Idle);
    assert_eq!(now.session_state["d"], SessionState::Working);
    assert_eq!(now.session_state["c"], SessionState::Ended);
}

#[test]
fn sessions_outside_main_are_left_out() {
    let rows = [
        agent("a", AgentGroup::Working),
        agent("x", AgentGroup::Working),
    ];
    let mut known = BTreeMap::new();
    let now = seen(&rows, &["a"], &mut known, &[]);
    assert_eq!(now.session_state.len(), 1);
    assert!(!now.git_locks.contains_key("x"));
    assert!(!known.contains_key("x"));
}

#[test]
fn locks_and_writes_are_read_from_the_sessions_folder_and_transcript() {
    let rows = [agent("a", AgentGroup::Completed)];
    let mut known = BTreeMap::new();
    let now = seen(&rows, &["a"], &mut known, &["/work/a"]);
    assert!(now.git_locks["a"]);
    assert_eq!(now.last_write_ms["a"], "/t/a.jsonl".len() as i64);
}

#[test]
fn an_ended_session_keeps_its_last_known_folder() {
    let mut known = BTreeMap::new();
    let rows = [agent("a", AgentGroup::Working)];
    seen(&rows, &["a"], &mut known, &["/work/a"]);
    let gone = seen(&[], &["a"], &mut known, &["/work/a"]);
    assert_eq!(gone.session_state["a"], SessionState::Ended);
    assert!(gone.git_locks["a"]);
    assert!(gone.last_write_ms.contains_key("a"));
    let dropped = seen(&[], &[], &mut known, &[]);
    assert!(dropped.session_state.is_empty());
    assert!(known.is_empty());
}

#[test]
fn main_ids_come_from_the_status() {
    let status = json!({"main": ["a", "b"], "me": "x"});
    assert_eq!(main_ids(&status), ids(&["a", "b"]));
    assert!(main_ids(&json!({})).is_empty());
}

fn repo(t: &TempDir) -> std::path::PathBuf {
    let root = t.path("repo");
    fs::create_dir_all(root.join(".git/refs/heads")).unwrap();
    fs::create_dir_all(root.join("src/deep")).unwrap();
    fs::write(root.join(".git/HEAD"), "ref: refs/heads/main\n").unwrap();
    root
}

#[test]
fn no_lock_means_not_locked() {
    let t = TempDir::new("snap-observe-none");
    let root = repo(&t);
    assert!(!git_locked(&root));
    assert!(!git_locked(&root.join("src/deep")));
    assert!(!git_locked(&t.path("nowhere")));
}

#[test]
fn an_index_or_head_lock_blocks() {
    let t = TempDir::new("snap-observe-index");
    let root = repo(&t);
    fs::write(root.join(".git/index.lock"), "").unwrap();
    assert!(git_locked(&root));
    assert!(git_locked(&root.join("src/deep")));
    fs::remove_file(root.join(".git/index.lock")).unwrap();
    fs::write(root.join(".git/HEAD.lock"), "").unwrap();
    assert!(git_locked(&root));
}

#[test]
fn a_ref_lock_blocks() {
    let t = TempDir::new("snap-observe-ref");
    let root = repo(&t);
    fs::create_dir_all(root.join(".git/refs/remotes/origin")).unwrap();
    fs::write(root.join(".git/refs/remotes/origin/main.lock"), "").unwrap();
    assert!(git_locked(&root));
    fs::remove_file(root.join(".git/refs/remotes/origin/main.lock")).unwrap();
    fs::write(root.join(".git/refs/heads/topic.lock"), "").unwrap();
    assert!(git_locked(&root));
}

#[test]
fn a_linked_worktree_reads_its_own_and_the_common_folder() {
    let t = TempDir::new("snap-observe-worktree");
    let root = repo(&t);
    let admin = root.join(".git/worktrees/w");
    fs::create_dir_all(&admin).unwrap();
    fs::write(admin.join("commondir"), "../..\n").unwrap();
    let work = t.path("w");
    fs::create_dir_all(&work).unwrap();
    fs::write(work.join(".git"), format!("gitdir: {}\n", admin.display())).unwrap();
    assert!(!git_locked(&work));
    fs::write(admin.join("index.lock"), "").unwrap();
    assert!(git_locked(&work));
    fs::remove_file(admin.join("index.lock")).unwrap();
    fs::write(root.join(".git/refs/heads/x.lock"), "").unwrap();
    assert!(git_locked(&work));
}

#[test]
fn refs_that_did_not_change_are_not_walked_again_and_a_new_lock_is_still_seen() {
    let t = TempDir::new("snap-observe-again");
    let root = repo(&t);
    let deep = root.join(".git/refs/remotes/origin/agent");
    fs::create_dir_all(&deep).unwrap();
    let mut looks = GitLooks::default();
    let later = SystemTime::now() + Duration::from_secs(10);
    for _ in 0..5 {
        assert!(!looks.locked(&root, later));
        assert!(!looks.locked(&root.join("src/deep"), later));
    }
    assert_eq!(
        looks.walks, 1,
        "nothing changed, so nothing is walked again"
    );
    pause();
    fs::write(deep.join("topic.lock"), "").unwrap();
    assert!(looks.locked(&root, later), "a lock deep in a known folder");
    assert!(looks.locked(&root, later), "and as long as it is there");
    fs::remove_file(deep.join("topic.lock")).unwrap();
    assert!(!looks.locked(&root, later));
    let walked = looks.walks;
    assert!(!looks.locked(&root, later));
    assert_eq!(looks.walks, walked);
    pause();
    fs::create_dir_all(root.join(".git/refs/tags/new")).unwrap();
    fs::write(root.join(".git/refs/tags/new/v1.lock"), "").unwrap();
    assert!(looks.locked(&root, later), "a lock in a folder that is new");
    fs::remove_dir_all(root.join(".git/refs/tags/new")).unwrap();
    fs::write(root.join(".git/index.lock"), "").unwrap();
    assert!(looks.locked(&root, later), "the index is always looked at");
}

fn pause() {
    std::thread::sleep(Duration::from_millis(20));
}

#[test]
fn a_look_is_kept_only_when_a_new_lock_must_change_a_folders_time() {
    let t = TempDir::new("snap-observe-settled");
    let root = repo(&t);
    let start = SystemTime::now();
    let mut looks = GitLooks::default();
    let mut walks = |secs: u64| {
        let before = looks.walks;
        assert!(!looks.locked(&root, start + Duration::from_secs(secs)));
        looks.walks - before
    };
    assert_eq!(walks(0), 1);
    assert_eq!(walks(1), 1, "the folders changed a moment ago");
    assert_eq!(walks(10), 1);
    assert_eq!(walks(39), 0, "nothing changed since");
    assert_eq!(walks(5), 1, "the clock went back");
    assert_eq!(walks(34), 0);
    assert_eq!(walks(35), 1, "half a minute is over");
}

#[cfg(unix)]
#[test]
fn a_refs_folder_that_is_a_link_shows_a_new_lock_too() {
    let t = TempDir::new("snap-observe-link");
    let root = repo(&t);
    let elsewhere = t.path("elsewhere");
    fs::rename(root.join(".git/refs"), &elsewhere).unwrap();
    std::os::unix::fs::symlink(&elsewhere, root.join(".git/refs")).unwrap();
    let mut looks = GitLooks::default();
    let later = SystemTime::now() + Duration::from_secs(10);
    assert!(!looks.locked(&root, later));
    pause();
    fs::write(elsewhere.join("stash.lock"), "").unwrap();
    assert!(looks.locked(&root, later));
}

#[cfg(unix)]
#[test]
fn a_look_that_could_not_list_a_folder_is_not_kept() {
    use std::os::unix::fs::PermissionsExt;
    let t = TempDir::new("snap-observe-unlisted");
    let root = repo(&t);
    let heads = root.join(".git/refs/heads");
    let allow = |mode: u32| {
        fs::set_permissions(&heads, fs::Permissions::from_mode(mode)).unwrap();
    };
    let mut looks = GitLooks::default();
    let later = SystemTime::now() + Duration::from_secs(10);
    allow(0o000);
    assert!(!looks.locked(&root, later));
    assert!(!looks.locked(&root, later));
    let blind = looks.walks;
    allow(0o755);
    assert_eq!(blind, 2, "a look that saw only a part is taken again");
    assert!(!looks.locked(&root, later));
    assert!(!looks.locked(&root, later));
    assert_eq!(looks.walks, 3);
}

#[test]
fn a_repository_nobody_asks_about_any_more_is_forgotten() {
    let t = TempDir::new("snap-observe-forget");
    let root = repo(&t);
    let mut looks = GitLooks::default();
    let later = SystemTime::now() + Duration::from_secs(10);
    assert!(!looks.locked(&root, later));
    looks.forget_unasked();
    assert!(!looks.locked(&root, later));
    looks.forget_unasked();
    assert_eq!((looks.walks, looks.unlocked.len()), (1, 1));
    looks.forget_unasked();
    assert_eq!(looks.unlocked.len(), 0);
}

fn listing(dir: &Path) -> Vec<(String, u64, std::time::SystemTime)> {
    let mut out = Vec::new();
    let mut stack = vec![dir.to_path_buf()];
    while let Some(d) = stack.pop() {
        for e in fs::read_dir(&d).unwrap().flatten() {
            let meta = fs::symlink_metadata(e.path()).unwrap();
            out.push((
                e.path().display().to_string(),
                meta.len(),
                meta.modified().unwrap(),
            ));
            if meta.is_dir() {
                stack.push(e.path());
            }
        }
    }
    out.sort();
    out
}

#[test]
fn looking_for_locks_changes_nothing() {
    let t = TempDir::new("snap-observe-readonly");
    let root = repo(&t);
    fs::write(root.join(".git/index.lock"), "").unwrap();
    let before = listing(&root);
    assert!(git_locked(&root));
    assert!(!git_locked(&t.path("nowhere")));
    assert_eq!(before, listing(&root));
}

#[test]
fn modified_ms_reports_a_files_write_time() {
    let t = TempDir::new("snap-observe-mtime");
    t.write("a.jsonl", "x");
    let file = t.path("a.jsonl");
    let at = modified_ms(&file).unwrap();
    let now = crate::acting_ops::now_ms();
    assert!((now - at).abs() < 60_000);
    assert!(modified_ms(&t.path("missing")).is_none());
}
