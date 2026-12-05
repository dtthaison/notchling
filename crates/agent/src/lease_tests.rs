use super::*;
use std::path::PathBuf;

const ID: &str = "5a1b0001-0000-4000-8000-000000000001";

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
        std::fs::read_to_string(lock_path(&self.0, ID))
            .unwrap()
            .trim()
            .to_owned()
    }
}

impl Drop for Home {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn alive(pid: u32) -> bool {
    pid == 4242
}

#[test]
fn a_running_session_holds_a_lock_with_its_pid_and_removes_it_on_exit() {
    let home = Home::new("hold");
    let lease = Lease::acquire_as(&home.0, ID, 777, &alive).unwrap();
    assert_eq!(home.lock_text(), "777");
    drop(lease);
    assert!(!lock_path(&home.0, ID).exists());
}

#[cfg(unix)]
#[test]
fn the_run_folder_is_private_and_the_lock_is_owner_only() {
    use std::os::unix::fs::PermissionsExt;
    let home = Home::new("modes");
    let _lease = Lease::acquire_as(&home.0, ID, 777, &alive).unwrap();
    let mode = |p: &Path| std::fs::metadata(p).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode(&home.0.join("run")), 0o700);
    assert_eq!(mode(&lock_path(&home.0, ID)), 0o600);
}

#[test]
fn the_real_acquire_writes_this_processs_pid() {
    let home = Home::new("real");
    let lease = Lease::acquire(&home.0, ID).unwrap();
    assert_eq!(home.lock_text(), std::process::id().to_string());
    drop(lease);
    assert!(!lock_path(&home.0, ID).exists());
}

#[test]
fn a_stale_lock_whose_process_is_gone_is_taken_over() {
    let home = Home::new("stale");
    home.lock("31337\n");
    let lease = Lease::acquire_as(&home.0, ID, 777, &alive).unwrap();
    assert_eq!(home.lock_text(), "777");
    drop(lease);
    assert!(!lock_path(&home.0, ID).exists());
}

#[test]
fn a_blank_lock_is_taken_over() {
    let home = Home::new("blank");
    home.lock("");
    assert!(Lease::acquire_as(&home.0, ID, 777, &alive).is_some());
}

#[test]
fn a_lock_held_by_another_live_process_is_left_alone() {
    let home = Home::new("live");
    home.lock("4242\n");
    assert!(Lease::acquire_as(&home.0, ID, 777, &alive).is_none());
    assert_eq!(home.lock_text(), "4242");
}

#[test]
fn a_lock_naming_this_process_is_taken_over() {
    let home = Home::new("same");
    home.lock("4242\n");
    assert!(Lease::acquire_as(&home.0, ID, 4242, &alive).is_some());
}

#[test]
fn dropping_a_lease_another_process_took_over_keeps_its_lock() {
    let home = Home::new("kept");
    let lease = Lease::acquire_as(&home.0, ID, 777, &alive).unwrap();
    home.lock("4242\n");
    drop(lease);
    assert!(lock_path(&home.0, ID).exists());
}

#[test]
fn an_id_that_could_leave_the_run_folder_gets_no_lock() {
    let home = Home::new("bad-id");
    assert!(Lease::acquire_as(&home.0, "../x", 777, &alive).is_none());
    assert!(Lease::acquire_as(&home.0, "", 777, &alive).is_none());
}
