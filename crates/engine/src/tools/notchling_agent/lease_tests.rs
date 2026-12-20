use super::lease::*;
use crate::sessions::testutil::TempDir;

const ID: &str = "5a1b0001-0000-4000-8000-000000000001";

fn alive(pid: u32) -> bool {
    pid == 4_194_399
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
    let me = std::process::id();
    let start = start_of(me).unwrap();
    dir.write(&format!("run/{ID}.lock"), &format!("{me} {start}\n"));
    assert!(held(dir.root(), ID, 0, 10 * RECENT_MS, &|pid| pid == me));
}

#[test]
fn a_lock_naming_a_live_pid_that_started_at_another_time_is_not_held() {
    let dir = TempDir::new("agent-lease-reused");
    let me = std::process::id();
    let start = start_of(me).unwrap();
    dir.write(&format!("run/{ID}.lock"), &format!("{me} {}\n", start + 1));
    assert!(!held(dir.root(), ID, 1_000, 1_001, &|pid| pid == me));
}

#[test]
fn a_lock_naming_a_dead_process_is_not_held_however_new_the_transcript() {
    let dir = TempDir::new("agent-lease-dead");
    dir.write(&format!("run/{ID}.lock"), "777 55\n");
    assert!(!held(dir.root(), ID, 1_000, 1_001, &alive));
}

#[test]
fn without_a_lock_the_transcripts_age_decides() {
    let dir = TempDir::new("agent-lease-none");
    assert!(held(dir.root(), ID, 1_000, 1_000 + RECENT_MS - 1, &alive));
    assert!(!held(dir.root(), ID, 1_000, 1_000 + RECENT_MS, &alive));
    assert!(!held(dir.root(), ID, 1_000 + RECENT_MS, 1_000, &alive));
}

#[test]
fn a_lock_that_does_not_parse_falls_back_to_the_age_too() {
    for (n, text) in [
        "",
        "4194399\n",
        "4194399 1000",
        "{\"v\":1,\"pid\":777}\n",
        "v1: 777\n",
        "1 1000\n",
        "0 1000\n",
        "4194399 1000 7\n",
        "4194399  1000\n",
        "-4194399 1000\n",
    ]
    .into_iter()
    .enumerate()
    {
        let dir = TempDir::new(&format!("agent-lease-blank-{n}"));
        dir.write(&format!("run/{ID}.lock"), text);
        assert!(held(dir.root(), ID, 1_000, 2_000, &alive), "{text:?}");
        assert!(
            !held(dir.root(), ID, 1_000, 1_000 + RECENT_MS, &alive),
            "{text:?}"
        );
    }
}

#[test]
fn a_lock_over_the_size_bound_is_not_read() {
    let dir = TempDir::new("agent-lease-big");
    let long = format!("4194399 {}\n", "1".repeat(MAX_LOCK_BYTES as usize));
    dir.write(&format!("run/{ID}.lock"), &long);
    assert_eq!(read_holder(&lock_path(dir.root(), ID)), None);
    assert!(!held(dir.root(), ID, 1_000, 1_000 + RECENT_MS, &alive));
}

#[test]
fn a_lock_is_two_integers_and_a_newline() {
    assert_eq!(
        parse("4194399 1000\n"),
        Some(Holder {
            pid: 4_194_399,
            start: 1000
        })
    );
    assert_eq!(
        parse(&render(Holder {
            pid: 2,
            start: u64::MAX
        })),
        Some(Holder {
            pid: 2,
            start: u64::MAX
        })
    );
    assert_eq!(parse("4194399 99999999999999999999999\n"), None);
    assert_eq!(parse("4294967296 1\n"), None);
}

#[test]
fn the_session_a_process_holds_is_found_by_its_pid_and_start() {
    let dir = TempDir::new("agent-lease-by-pid");
    dir.write(&format!("run/{ID}.lock"), "4194399 1000\n");
    dir.write("run/other.lock", "99 1000\n");
    dir.write("run/notes.txt", "4194399 1000\n");
    let mine = Holder {
        pid: 4_194_399,
        start: 1000,
    };
    assert_eq!(id_held_by(dir.root(), mine).as_deref(), Some(ID));
    assert_eq!(
        id_held_by(
            dir.root(),
            Holder {
                pid: 4_194_399,
                start: 1001
            }
        ),
        None
    );
    assert_eq!(
        id_held_by(
            dir.root(),
            Holder {
                pid: 5,
                start: 1000
            }
        ),
        None
    );
}

#[test]
fn two_locks_naming_one_process_name_no_session() {
    let dir = TempDir::new("agent-lease-two");
    dir.write(&format!("run/{ID}.lock"), "4194399 1000\n");
    dir.write("run/second.lock", "4194399 1000\n");
    let mine = Holder {
        pid: 4_194_399,
        start: 1000,
    };
    assert_eq!(id_held_by(dir.root(), mine), None);
}

#[test]
fn a_process_can_report_its_own_start_time() {
    assert!(start_of(std::process::id()).is_some_and(|start| start > 0));
}

#[test]
fn a_claimed_lock_stays_readable_by_another_handle_and_refuses_a_second_claim() {
    let dir = TempDir::new("agent-lease-claimed");
    let me = std::process::id();
    let holder = Holder {
        pid: me,
        start: start_of(me).unwrap(),
    };
    dir.write(&format!("run/{ID}.lock"), &render(holder));
    let claimed = claim(dir.root(), ID).unwrap();
    assert_eq!(read_holder(&lock_path(dir.root(), ID)), Some(holder));
    assert!(held_by_lock(dir.root(), ID, &|pid| pid == me));
    assert_eq!(id_held_by(dir.root(), holder).as_deref(), Some(ID));
    assert!(claim(dir.root(), ID).is_none());
    drop(claimed);
    assert!(claim(dir.root(), ID).is_some());
}

#[test]
fn a_session_with_no_lock_file_is_not_held_by_lock_however_fresh_the_transcript() {
    let dir = TempDir::new("agent-lease-by-lock");
    assert!(held(dir.root(), ID, 1_000, 1_001, &alive));
    assert!(!held_by_lock(dir.root(), ID, &alive));
}
