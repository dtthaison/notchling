use super::*;
use std::path::PathBuf;

const ID: &str = "5a1b0001-0000-4000-8000-000000000001";

const ME: Holder = Holder {
    pid: 777,
    start: 100,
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

    fn held_elsewhere(&self) -> File {
        std::fs::create_dir_all(self.0.join("run")).unwrap();
        let file = open_lock(&lock_path(&self.0, ID)).unwrap();
        assert!(shared::try_lock(&file));
        file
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

#[test]
fn a_running_session_holds_a_lock_with_its_pid_and_start_and_empties_it_on_exit() {
    let home = Home::new("hold");
    let lease = Lease::acquire_as(&home.0, ID, ME).unwrap();
    assert_eq!(home.lock_text(), "777 100\n");
    drop(lease);
    assert_eq!(home.lock_text(), "");
    assert_eq!(shared::read_holder(&lock_path(&home.0, ID)), None);
}

#[test]
fn a_held_lease_can_be_read_by_another_handle_and_reads_as_held_until_dropped() {
    let home = Home::new("readable");
    let pid = std::process::id();
    let me = Holder {
        pid,
        start: shared::start_of(pid).unwrap(),
    };
    let alive = |other: u32| other == pid;
    let lease = Lease::acquire_as(&home.0, ID, me).unwrap();
    assert_eq!(shared::read_holder(&lock_path(&home.0, ID)), Some(me));
    assert!(shared::held_by_lock(&home.0, ID, &alive));
    assert!(shared::held(&home.0, ID, 0, i64::MAX, &alive));
    assert_eq!(shared::id_held_by(&home.0, me).as_deref(), Some(ID));
    assert!(shared::claim(&home.0, ID).is_none());
    drop(lease);
    assert_eq!(shared::read_holder(&lock_path(&home.0, ID)), None);
    assert!(!shared::held_by_lock(&home.0, ID, &alive));
    assert!(!shared::held(&home.0, ID, 0, i64::MAX, &alive));
    assert_eq!(shared::id_held_by(&home.0, me), None);
    assert!(shared::claim(&home.0, ID).is_some());
}

#[test]
fn only_the_lock_file_is_in_the_run_folder() {
    let home = Home::new("tidy");
    let _lease = Lease::acquire_as(&home.0, ID, ME).unwrap();
    assert_eq!(home.run_files(), vec![format!("{ID}.lock")]);
}

#[cfg(unix)]
#[test]
fn the_run_folder_is_private_and_the_lock_is_owner_only() {
    use std::os::unix::fs::PermissionsExt;
    let home = Home::new("modes");
    let _lease = Lease::acquire_as(&home.0, ID, ME).unwrap();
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
    assert!(Lease::acquire(&home.0, ID).is_some());
}

#[test]
fn a_lock_left_by_a_process_that_is_gone_is_taken_over_whatever_it_says() {
    for (n, text) in [
        "4242 5\n",
        "",
        "{\"pid\":4242}\n",
        "1 1\n",
        "garbage",
        &format!("4242 {}\n", "5".repeat(200)),
    ]
    .into_iter()
    .enumerate()
    {
        let home = Home::new(&format!("stale-{n}"));
        home.lock(text);
        let lease = Lease::acquire_as(&home.0, ID, ME);
        assert!(lease.is_some(), "{text:?}");
        assert_eq!(home.lock_text(), "777 100\n", "{text:?}");
    }
}

#[test]
fn a_lock_held_by_another_live_process_is_left_alone() {
    let home = Home::new("live");
    home.lock("4242 5\n");
    let other = home.held_elsewhere();
    assert!(Lease::acquire_as(&home.0, ID, ME).is_none());
    assert_eq!(home.lock_text(), "4242 5\n");
    drop(other);
    assert!(Lease::acquire_as(&home.0, ID, ME).is_some());
}

#[test]
fn a_second_lease_for_the_same_session_is_refused_while_the_first_lives() {
    let home = Home::new("twice");
    let first = Lease::acquire_as(&home.0, ID, ME).unwrap();
    assert!(Lease::acquire_as(&home.0, ID, ME).is_none());
    assert_eq!(home.lock_text(), "777 100\n");
    drop(first);
}

#[test]
fn an_id_that_could_leave_the_run_folder_gets_no_lock() {
    let home = Home::new("bad-id");
    assert!(Lease::acquire_as(&home.0, "../x", ME).is_none());
    assert!(Lease::acquire_as(&home.0, "", ME).is_none());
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
                    Lease::acquire_as(path, ID, me)
                })
            })
            .collect();
        tasks.into_iter().map(|t| t.join().unwrap()).collect()
    });
    assert_eq!(winners.iter().flatten().count(), 1);
    assert_eq!(home.run_files(), vec![format!("{ID}.lock")]);
    let text = home.lock_text();
    assert!(
        shared::parse(&text).is_some_and(|h| h.pid >= 1000),
        "{text}"
    );
}

#[test]
fn a_lease_for_a_session_that_is_gone_keeps_the_lock_file_so_two_holders_never_meet() {
    let home = Home::new("gone");
    let path = lock_path(&home.0, ID);
    make_run_dir(path.parent().unwrap()).unwrap();
    let other = open_lock(&path).unwrap();
    let missed = Lease::acquire_for(&home.0, ID, || Err::<(), &str>("gone"));
    assert!(matches!(missed, Some(Err("gone"))));
    assert!(shared::try_lock(&other));
    assert!(Lease::acquire(&home.0, ID).is_none());
    assert!(Lease::acquire_for(&home.0, ID, || Ok::<u8, &str>(7)).is_none());
    drop(other);
    let kept = Lease::acquire_for(&home.0, ID, || Ok::<u8, &str>(7));
    assert!(matches!(kept, Some(Ok((_, 7)))));
}

#[cfg(not(windows))]
#[test]
fn a_dropped_lease_is_free_at_once_though_a_starting_child_still_has_a_copy_of_the_file() {
    let home = Home::new("copy");
    let lease = Lease::acquire(&home.0, ID).unwrap();
    let copy = lease.file.try_clone().unwrap();
    drop(lease);
    assert!(Lease::acquire(&home.0, ID).is_some());
    drop(copy);
}
