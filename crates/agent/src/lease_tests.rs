use super::*;
use std::path::PathBuf;

const ID: &str = "5a1b0001-0000-4000-8000-000000000001";

const ME: Holder = Holder {
    pid: 777,
    start: 100,
};
const OTHER: Holder = Holder {
    pid: 4242,
    start: 5,
};

struct Home(PathBuf);

impl Home {
    fn new(tag: &str) -> Home {
        let dir = std::env::temp_dir().join(format!("nl-lease-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Home(dir)
    }

    fn lock(&self, text: &str) {
        std::fs::create_dir_all(self.0.join("run")).unwrap();
        std::fs::write(lock_path(&self.0, ID), text).unwrap();
    }

    fn lock_text(&self) -> String {
        std::fs::read_to_string(lock_path(&self.0, ID)).unwrap()
    }

    fn run_files(&self) -> Vec<String> {
        let mut names: Vec<String> = std::fs::read_dir(self.0.join("run"))
            .unwrap()
            .flatten()
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        names
    }
}

impl Drop for Home {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn only_other(holder: Holder) -> bool {
    holder == OTHER || holder == ME
}

fn nobody(_: Holder) -> bool {
    false
}

#[test]
fn a_running_session_holds_a_lock_with_its_pid_and_start_and_removes_it_on_exit() {
    let home = Home::new("hold");
    let lease = Lease::acquire_as(&home.0, ID, ME, &nobody).unwrap();
    assert_eq!(home.lock_text(), "777 100\n");
    drop(lease);
    assert!(!lock_path(&home.0, ID).exists());
}

#[test]
fn no_temporary_file_is_left_beside_the_lock() {
    let home = Home::new("tidy");
    let _lease = Lease::acquire_as(&home.0, ID, ME, &nobody).unwrap();
    assert_eq!(home.run_files(), vec![format!("{ID}.lock")]);
}

#[cfg(unix)]
#[test]
fn the_run_folder_is_private_and_the_lock_is_owner_only() {
    use std::os::unix::fs::PermissionsExt;
    let home = Home::new("modes");
    let _lease = Lease::acquire_as(&home.0, ID, ME, &nobody).unwrap();
    let mode = |p: &Path| std::fs::metadata(p).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode(&home.0.join("run")), 0o700);
    assert_eq!(mode(&lock_path(&home.0, ID)), 0o600);
}

#[test]
fn the_real_acquire_writes_this_processs_pid_and_start_time() {
    let home = Home::new("real");
    let pid = std::process::id();
    let start = shared::start_of(pid).unwrap();
    let lease = Lease::acquire(&home.0, ID).unwrap();
    assert_eq!(home.lock_text(), format!("{pid} {start}\n"));
    assert!(Lease::acquire(&home.0, ID).is_none());
    drop(lease);
    assert!(!lock_path(&home.0, ID).exists());
}

#[test]
fn a_stale_lock_whose_process_is_gone_is_taken_over() {
    let home = Home::new("stale");
    home.lock("31337 9\n");
    let lease = Lease::acquire_as(&home.0, ID, ME, &only_other).unwrap();
    assert_eq!(home.lock_text(), "777 100\n");
    assert_eq!(home.run_files(), vec![format!("{ID}.lock")]);
    drop(lease);
    assert!(!lock_path(&home.0, ID).exists());
}

#[test]
fn a_lock_naming_a_reused_pid_with_another_start_is_taken_over() {
    let home = Home::new("reused");
    home.lock("4242 6\n");
    let lease = Lease::acquire_as(&home.0, ID, ME, &only_other);
    assert!(lease.is_some());
    assert_eq!(home.lock_text(), "777 100\n");
}

#[test]
fn a_lock_that_does_not_parse_is_taken_over() {
    for (n, text) in [
        "",
        "4242\n",
        "{\"pid\":4242}\n",
        "1 1\n",
        "4242 5",
        "garbage",
    ]
    .into_iter()
    .enumerate()
    {
        let home = Home::new(&format!("junk-{n}"));
        home.lock(text);
        let lease = Lease::acquire_as(&home.0, ID, ME, &only_other);
        assert!(lease.is_some(), "{text:?}");
        assert_eq!(home.lock_text(), "777 100\n");
    }
}

#[test]
fn a_lock_over_the_size_bound_is_taken_over() {
    let home = Home::new("big");
    home.lock(&format!("4242 {}\n", "5".repeat(200)));
    assert!(Lease::acquire_as(&home.0, ID, ME, &only_other).is_some());
}

#[test]
fn a_lock_held_by_another_live_process_is_left_alone() {
    let home = Home::new("live");
    home.lock("4242 5\n");
    assert!(Lease::acquire_as(&home.0, ID, ME, &only_other).is_none());
    assert_eq!(home.lock_text(), "4242 5\n");
    assert_eq!(home.run_files(), vec![format!("{ID}.lock")]);
}

#[test]
fn a_second_lease_for_the_same_process_is_refused() {
    let home = Home::new("same");
    let first = Lease::acquire_as(&home.0, ID, ME, &only_other).unwrap();
    assert!(Lease::acquire_as(&home.0, ID, ME, &only_other).is_none());
    drop(first);
    assert!(!lock_path(&home.0, ID).exists());
}

#[test]
fn dropping_a_lease_another_process_took_over_keeps_its_lock() {
    let home = Home::new("kept");
    let lease = Lease::acquire_as(&home.0, ID, ME, &nobody).unwrap();
    home.lock("4242 5\n");
    drop(lease);
    assert_eq!(home.lock_text(), "4242 5\n");
}

#[test]
fn an_id_that_could_leave_the_run_folder_gets_no_lock() {
    let home = Home::new("bad-id");
    assert!(Lease::acquire_as(&home.0, "../x", ME, &nobody).is_none());
    assert!(Lease::acquire_as(&home.0, "", ME, &nobody).is_none());
}

#[test]
fn many_processes_racing_for_one_lock_leave_one_winner() {
    let home = Home::new("race");
    let winners: Vec<Option<Lease>> = std::thread::scope(|scope| {
        let tasks: Vec<_> = (0..8u32)
            .map(|n| {
                let path = &home.0;
                scope.spawn(move || {
                    let me = Holder {
                        pid: 1000 + n,
                        start: 1,
                    };
                    Lease::acquire_as(path, ID, me, &|h| h.pid >= 1000)
                })
            })
            .collect();
        tasks.into_iter().map(|t| t.join().unwrap()).collect()
    });
    assert_eq!(winners.iter().flatten().count(), 1);
    assert_eq!(home.run_files(), vec![format!("{ID}.lock")]);
}
