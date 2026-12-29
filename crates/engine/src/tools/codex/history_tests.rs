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
    assert_eq!(sync_back(&staged), SyncBack::Clean);
    assert!(!staged.lane_file.exists());
    assert_eq!(fs::read(&staged.shared_file).unwrap(), b"line1\n");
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
    assert_eq!(fs::read(&staged.lane_file).unwrap(), b"line1\nlane-new\n");
}

#[test]
fn shorter_lane_file_never_overwrites_shared() {
    let (_dir, shared, lane) = setup("shorter-lane");
    let staged = stage_session(&shared, &lane, SESSION).unwrap();
    fs::write(&staged.lane_file, b"x\n").unwrap();
    assert_eq!(sync_back(&staged), SyncBack::Conflict);
    assert_eq!(fs::read(&staged.shared_file).unwrap(), b"line1\n");
    assert_eq!(fs::read(&staged.lane_file).unwrap(), b"x\n");
}

#[test]
fn shared_change_with_unchanged_lane_keeps_shared_and_cleans_lane() {
    let (_dir, shared, lane) = setup("shared-only");
    let staged = stage_session(&shared, &lane, SESSION).unwrap();
    fs::write(&staged.shared_file, b"line1\nshared-only\n").unwrap();
    assert_eq!(sync_back(&staged), SyncBack::Clean);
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
    assert_eq!(sync_back(&next), SyncBack::Clean);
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
    assert_eq!(fs::read(&staged.lane_file).unwrap(), b"other\nline2\n");
}
