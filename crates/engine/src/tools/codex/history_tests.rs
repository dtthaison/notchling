use super::*;
use std::fs;
use std::path::PathBuf;

struct Dir(PathBuf);

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

const SESSION: &str = "019a5c3e-hist-7bbb-8ccc-000000000001";
const REL: &str =
    "2026/11/08/rollout-2026-11-08T09-00-00-019a5c3e-hist-7bbb-8ccc-000000000001.jsonl";
const OTHER_REL: &str =
    "2026/11/08/rollout-2026-11-08T09-00-00-019a5c3e-hist-7bbb-8ccc-000000000002.jsonl";

fn setup(tag: &str) -> (Dir, PathBuf, PathBuf) {
    let root = std::env::temp_dir().join(format!("nl-codex-hist-{tag}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    let shared = root.join("shared");
    let lane = root.join("lane");
    fs::create_dir_all(shared.join("sessions/2026/11/08")).unwrap();
    fs::create_dir_all(lane.join("sessions")).unwrap();
    fs::write(shared.join("sessions").join(REL), b"line1\n").unwrap();
    fs::write(shared.join("sessions").join(OTHER_REL), b"other\n").unwrap();
    (Dir(root), shared, lane)
}

#[test]
fn stages_only_requested_session_at_same_relative_path() {
    let (_dir, shared, lane) = setup("stage-one");
    let staged = stage_session(&shared, &lane, SESSION).unwrap();
    assert_eq!(staged.shared_file, shared.join("sessions").join(REL));
    assert_eq!(staged.lane_file, lane.join("sessions").join(REL));
    assert_eq!(fs::read(&staged.lane_file).unwrap(), b"line1\n");
    assert!(!lane.join("sessions").join(OTHER_REL).exists());
    assert_eq!(sync_back(&staged), SyncBack::Unchanged);
    assert!(!staged.lane_file.exists());
    assert_eq!(fs::read(&staged.shared_file).unwrap(), b"line1\n");
}

#[test]
fn a_history_keeps_the_time_of_its_last_message_wherever_it_goes() {
    let (_dir, shared, lane) = setup("times");
    let written = |file: &Path| fs::metadata(file).unwrap().modified().unwrap();
    let set = |file: &Path, secs: u64| {
        let at = std::time::UNIX_EPOCH + std::time::Duration::from_secs(secs);
        let open = File::options().append(true).open(file).unwrap();
        open.set_modified(at).unwrap();
        at
    };
    let first = set(&shared.join("sessions").join(REL), 1_790_000_000);
    let staged = stage_session(&shared, &lane, SESSION).unwrap();
    assert_eq!(written(&staged.lane_file), first);
    fs::write(&staged.lane_file, b"line1\nline2\n").unwrap();
    let last = set(&staged.lane_file, 1_790_000_600);
    assert_eq!(sync_back(&staged), SyncBack::Updated);
    assert_eq!(written(&staged.shared_file), last);

    let only = lane.join("sessions").join(OTHER_REL);
    fs::create_dir_all(only.parent().unwrap()).unwrap();
    fs::remove_file(shared.join("sessions").join(OTHER_REL)).unwrap();
    fs::write(&only, b"other\n").unwrap();
    let alone = set(&only, 1_790_000_900);
    let other = "019a5c3e-hist-7bbb-8ccc-000000000002";
    let brought = bring_home(&shared, std::slice::from_ref(&lane), other);
    assert_eq!(brought, Ok(SyncBack::Updated));
    assert_eq!(written(&shared.join("sessions").join(OTHER_REL)), alone);
}

#[test]
fn longer_lane_file_syncs_back_when_shared_is_unchanged() {
    let (_dir, shared, lane) = setup("grow-lane");
    let staged = stage_session(&shared, &lane, SESSION).unwrap();
    fs::write(&staged.lane_file, b"line1\nline2\n").unwrap();
    assert_eq!(sync_back(&staged), SyncBack::Updated);
    assert_eq!(fs::read(&staged.shared_file).unwrap(), b"line1\nline2\n");
    assert!(!staged.lane_file.exists());
}

fn conflict_files(lane: &Path) -> Vec<PathBuf> {
    let parent = lane.parent().unwrap();
    let prefix = format!("{}-conflict-", lane.file_name().unwrap().to_string_lossy());
    fs::read_dir(parent)
        .unwrap()
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            p.file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| n.starts_with(&prefix))
        })
        .collect()
}

#[test]
fn shared_change_while_lane_grew_keeps_both_without_overwriting() {
    let (_dir, shared, lane) = setup("conflict-both");
    let staged = stage_session(&shared, &lane, SESSION).unwrap();
    fs::write(&staged.shared_file, b"line1\nshared-new\n").unwrap();
    fs::write(&staged.lane_file, b"line1\nlane-new\n").unwrap();
    assert_eq!(sync_back(&staged), SyncBack::Conflict);
    assert_eq!(
        fs::read(&staged.shared_file).unwrap(),
        b"line1\nshared-new\n"
    );
    assert!(!staged.lane_file.exists());
    let moved = conflict_files(&lane);
    assert_eq!(moved.len(), 1, "{moved:?}");
    assert_eq!(fs::read(&moved[0]).unwrap(), b"line1\nlane-new\n");
}

#[test]
fn shorter_lane_file_never_overwrites_shared() {
    let (_dir, shared, lane) = setup("shorter-lane");
    let staged = stage_session(&shared, &lane, SESSION).unwrap();
    fs::write(&staged.lane_file, b"x\n").unwrap();
    assert_eq!(sync_back(&staged), SyncBack::Conflict);
    assert_eq!(fs::read(&staged.shared_file).unwrap(), b"line1\n");
    assert!(!staged.lane_file.exists());
    let moved = conflict_files(&lane);
    assert_eq!(moved.len(), 1, "{moved:?}");
    assert_eq!(fs::read(&moved[0]).unwrap(), b"x\n");
}

#[test]
fn shared_change_with_unchanged_lane_keeps_shared_and_cleans_lane() {
    let (_dir, shared, lane) = setup("shared-only");
    let staged = stage_session(&shared, &lane, SESSION).unwrap();
    fs::write(&staged.shared_file, b"line1\nshared-only\n").unwrap();
    assert_eq!(sync_back(&staged), SyncBack::Unchanged);
    assert_eq!(
        fs::read(&staged.shared_file).unwrap(),
        b"line1\nshared-only\n"
    );
    assert!(!staged.lane_file.exists());
}

#[test]
fn existing_diverged_lane_file_is_refused_without_overwrite() {
    let (_dir, shared, lane) = setup("pre-conflict");
    let existing = lane.join("sessions").join(REL);
    fs::create_dir_all(existing.parent().unwrap()).unwrap();
    fs::write(&existing, b"previous-conflict\n").unwrap();
    assert_eq!(
        stage_session(&shared, &lane, SESSION).unwrap_err(),
        StageError::Conflict
    );
    assert_eq!(fs::read(&existing).unwrap(), b"previous-conflict\n");
}

#[cfg(unix)]
#[test]
fn symlinked_lane_sessions_is_refused() {
    let (_dir, shared, lane) = setup("symlink");
    let decoy = shared.join("decoy");
    fs::create_dir_all(&decoy).unwrap();
    fs::remove_dir_all(lane.join("sessions")).unwrap();
    std::os::unix::fs::symlink(&decoy, lane.join("sessions")).unwrap();
    assert_eq!(
        stage_session(&shared, &lane, SESSION).unwrap_err(),
        StageError::Symlink
    );
}

#[test]
fn stage_session_finishes_copy_back_when_shared_is_prefix_of_lane() {
    let (_dir, shared, lane) = setup("stage-resume-lane");
    let staged = stage_session(&shared, &lane, SESSION).unwrap();
    fs::write(&staged.lane_file, b"line1\nline2\n").unwrap();
    let next = stage_session(&shared, &lane, SESSION).unwrap();
    assert_eq!(next.base_len, 12);
    assert_eq!(fs::read(&next.shared_file).unwrap(), b"line1\nline2\n");
    assert_eq!(fs::read(&next.lane_file).unwrap(), b"line1\nline2\n");
    assert_eq!(sync_back(&next), SyncBack::Unchanged);
    assert!(!next.lane_file.exists());
}

#[test]
fn stage_session_updates_lane_when_lane_is_prefix_of_shared() {
    let (_dir, shared, lane) = setup("stage-resume-shared");
    let lane_file = lane.join("sessions").join(REL);
    fs::create_dir_all(lane_file.parent().unwrap()).unwrap();
    fs::write(&lane_file, b"line1\n").unwrap();
    fs::write(shared.join("sessions").join(REL), b"line1\nline2\n").unwrap();
    let staged = stage_session(&shared, &lane, SESSION).unwrap();
    assert_eq!(staged.base_len, 12);
    assert_eq!(fs::read(&staged.lane_file).unwrap(), b"line1\nline2\n");
    assert_eq!(fs::read(&staged.shared_file).unwrap(), b"line1\nline2\n");
}

#[test]
fn sync_back_keeps_longer_shared_when_lane_is_prefix() {
    let (_dir, shared, lane) = setup("sync-shared-longer");
    let staged = stage_session(&shared, &lane, SESSION).unwrap();
    fs::write(&staged.lane_file, b"line1\npart\n").unwrap();
    fs::write(&staged.shared_file, b"line1\npart\nmore\n").unwrap();
    assert_eq!(sync_back(&staged), SyncBack::Clean);
    assert_eq!(
        fs::read(&staged.shared_file).unwrap(),
        b"line1\npart\nmore\n"
    );
    assert!(!staged.lane_file.exists());
}

#[test]
fn sync_back_copies_lane_when_shared_grew_as_prefix_of_lane() {
    let (_dir, shared, lane) = setup("sync-lane-longer");
    let staged = stage_session(&shared, &lane, SESSION).unwrap();
    fs::write(&staged.shared_file, b"line1\npart\n").unwrap();
    fs::write(&staged.lane_file, b"line1\npart\nmore\n").unwrap();
    assert_eq!(sync_back(&staged), SyncBack::Updated);
    assert_eq!(
        fs::read(&staged.shared_file).unwrap(),
        b"line1\npart\nmore\n"
    );
    assert!(!staged.lane_file.exists());
}

#[test]
fn sync_back_refuses_lane_file_with_different_prefix_same_or_longer_len() {
    let (_dir, shared, lane) = setup("sync-diff-prefix");
    let staged = stage_session(&shared, &lane, SESSION).unwrap();
    fs::write(&staged.lane_file, b"other\nline2\n").unwrap();
    assert_eq!(sync_back(&staged), SyncBack::Conflict);
    assert_eq!(fs::read(&staged.shared_file).unwrap(), b"line1\n");
    assert!(!staged.lane_file.exists());
    let moved = conflict_files(&lane);
    assert_eq!(moved.len(), 1, "{moved:?}");
    assert_eq!(fs::read(&moved[0]).unwrap(), b"other\nline2\n");
}

#[test]
fn bring_home_skips_symlinked_sessions_and_recovers_subagents() {
    let (_dir, shared, lane) = setup("bring-home-sub");
    let sub_id = "019a5c3e-hist-7bbb-8ccc-000000000077";
    let sub_rel =
        "2026/11/08/rollout-2026-11-08T09-05-00-019a5c3e-hist-7bbb-8ccc-000000000077.jsonl";
    let lane_file = lane.join("sessions").join(REL);
    let sub_lane = lane.join("sessions").join(sub_rel);
    fs::create_dir_all(lane_file.parent().unwrap()).unwrap();
    fs::write(&lane_file, b"line1\nrecovered\n").unwrap();
    let sub_body = format!(
        "{{\"type\":\"session_meta\",\"payload\":{{\"id\":\"{sub_id}\",\"parent_thread_id\":\"{SESSION}\",\"cwd\":\"tmp\"}}}}\n"
    );
    fs::write(&sub_lane, &sub_body).unwrap();

    #[cfg(unix)]
    {
        let linked = shared.parent().unwrap().join("linked-lane");
        fs::create_dir_all(&linked).unwrap();
        std::os::unix::fs::symlink(shared.join("sessions"), linked.join("sessions")).unwrap();
        assert_eq!(
            bring_home(&shared, &[linked], SESSION).unwrap(),
            SyncBack::Clean
        );
        assert!(shared.join("sessions").join(REL).exists());
    }

    assert_eq!(
        bring_home(&shared, std::slice::from_ref(&lane), SESSION).unwrap(),
        SyncBack::Updated
    );
    assert_eq!(
        fs::read(shared.join("sessions").join(REL)).unwrap(),
        b"line1\nrecovered\n"
    );
    assert_eq!(
        fs::read(shared.join("sessions").join(sub_rel)).unwrap(),
        sub_body.as_bytes()
    );
    assert!(!lane_file.exists());
    assert!(!sub_lane.exists());
}

#[test]
fn stage_session_deletes_old_temp_files_for_this_session_only() {
    let (_dir, shared, lane) = setup("temp-cleanup");
    let shared_dir = shared.join("sessions/2026/11/08");
    let lane_dir = lane.join("sessions/2026/11/08");
    fs::create_dir_all(&lane_dir).unwrap();
    let shared_name = Path::new(REL).file_name().unwrap().to_string_lossy();
    let other_name = Path::new(OTHER_REL).file_name().unwrap().to_string_lossy();
    let old_shared_tmp = shared_dir.join(format!(".{shared_name}.nl-1-2-3.tmp"));
    let old_lane_tmp = lane_dir.join(format!(".{shared_name}.nl-4-5-6.tmp"));
    let other_tmp = shared_dir.join(format!(".{other_name}.nl-7-8-9.tmp"));
    fs::write(&old_shared_tmp, b"partial").unwrap();
    fs::write(&old_lane_tmp, b"partial").unwrap();
    fs::write(&other_tmp, b"other-partial").unwrap();

    let _ = stage_session(&shared, &lane, SESSION).unwrap();

    assert!(!old_shared_tmp.exists());
    assert!(!old_lane_tmp.exists());
    assert!(other_tmp.exists());
}

#[test]
fn a_subagent_waits_in_the_lane_for_its_own_subagent() {
    let (_dir, shared, lane) = setup("waits-for-child");
    let id = |n: u32| format!("019a5c3e-hist-7bbb-8ccc-0000000000{n}");
    let rel = |n: u32| format!("2026/11/08/rollout-2026-11-08T09-05-{n}-{}.jsonl", id(n));
    let write = |n: u32, parent: &str| {
        let path = lane.join("sessions").join(rel(n));
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        let body = serde_json::json!({"type": "session_meta",
            "payload": {"id": id(n), "parent_thread_id": parent, "cwd": "tmp"}});
        fs::write(&path, format!("{body}\n")).unwrap();
        path
    };
    let sub = write(21, SESSION);
    let below = write(22, &id(21));
    fs::create_dir_all(lane.join("thread-writer-locks")).unwrap();
    let held = writer::lock(&lane, &id(22)).unwrap().unwrap();

    let homes = std::slice::from_ref(&lane);
    assert_eq!(
        bring_home(&shared, homes, SESSION).unwrap(),
        SyncBack::Deferred
    );
    assert!(sub.exists(), "without it nothing finds the one below");
    assert!(below.exists());

    drop(held);
    bring_home(&shared, homes, SESSION).unwrap();
    for n in [21, 22] {
        assert!(shared.join("sessions").join(rel(n)).exists(), "{n}");
    }
    assert!(!sub.exists() && !below.exists());
}

#[test]
fn a_deleted_session_leaves_no_copy_that_was_set_aside() {
    let (_dir, shared, lane) = setup("forget-aside");
    let staged = stage_session(&shared, &lane, SESSION).unwrap();
    fs::write(&staged.lane_file, b"line1\nlane\n").unwrap();
    fs::write(&staged.shared_file, b"line1\nshared\n").unwrap();
    assert_eq!(sync_back(&staged), SyncBack::Conflict);
    assert_eq!(conflict_files(&lane).len(), 1);
    let homes = std::slice::from_ref(&lane);
    forget_set_aside(homes, "019a5c3e-hist-7bbb-8ccc-000000000002");
    forget_set_aside(homes, "");
    assert_eq!(conflict_files(&lane).len(), 1, "another session's copy");
    forget_set_aside(homes, SESSION);
    assert!(conflict_files(&lane).is_empty());
    assert!(staged.shared_file.exists());
}
