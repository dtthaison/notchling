use super::lease::*;
use crate::sessions::testutil::TempDir;

const ID: &str = "5a1b0001-0000-4000-8000-000000000001";

fn alive(pid: u32) -> bool {
    pid == 4242
}

#[test]
fn the_lease_is_the_run_folders_lock_file() {
    let dir = TempDir::new("agent-lease-path");
    assert_eq!(
        lock_path(dir.root(), ID),
        dir.root().join("run").join(format!("{ID}.lock"))
    );
}

#[test]
fn a_lock_naming_a_live_process_is_held_however_old_the_transcript() {
    let dir = TempDir::new("agent-lease-live");
    dir.write(&format!("run/{ID}.lock"), "4242\n");
    assert!(held(dir.root(), ID, 0, 10 * RECENT_MS, &alive));
}

#[test]
fn a_lock_naming_a_dead_process_is_not_held_however_new_the_transcript() {
    let dir = TempDir::new("agent-lease-dead");
    dir.write(&format!("run/{ID}.lock"), "{\"pid\":777}\n");
    assert!(!held(dir.root(), ID, 1_000, 1_001, &alive));
}

#[test]
fn without_a_lock_the_transcripts_age_decides() {
    let dir = TempDir::new("agent-lease-none");
    assert!(held(dir.root(), ID, 1_000, 1_000 + RECENT_MS - 1, &alive));
    assert!(!held(dir.root(), ID, 1_000, 1_000 + RECENT_MS, &alive));
}

#[test]
fn a_lock_without_a_pid_falls_back_to_the_age_too() {
    let dir = TempDir::new("agent-lease-blank");
    dir.write(&format!("run/{ID}.lock"), "");
    assert!(held(dir.root(), ID, 1_000, 2_000, &alive));
    assert!(!held(dir.root(), ID, 1_000, 1_000 + RECENT_MS, &alive));
}

#[test]
fn the_session_a_process_holds_is_found_by_its_pid() {
    let dir = TempDir::new("agent-lease-by-pid");
    dir.write(&format!("run/{ID}.lock"), "4242\n");
    dir.write("run/other.lock", "99\n");
    dir.write("run/notes.txt", "4242\n");
    assert_eq!(id_held_by(dir.root(), 4242).as_deref(), Some(ID));
    assert_eq!(id_held_by(dir.root(), 5), None);
    assert_eq!(holder_pid(dir.root(), ID), Some(4242));
}

#[test]
fn two_locks_naming_one_pid_name_no_session() {
    let dir = TempDir::new("agent-lease-two");
    dir.write(&format!("run/{ID}.lock"), "4242\n");
    dir.write("run/second.lock", "4242\n");
    assert_eq!(id_held_by(dir.root(), 4242), None);
}
