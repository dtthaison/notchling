use super::*;
use std::fs::File;
use std::time::Duration;

struct Scratch(PathBuf);

impl Scratch {
    fn new(name: &str) -> Scratch {
        let dir = std::env::temp_dir().join(format!("nl-active-{name}-{}", std::process::id()));
        std::fs::remove_dir_all(&dir).ok();
        std::fs::create_dir_all(&dir).expect("a folder");
        Scratch(dir)
    }

    fn write(&self, name: &str, age: u64) {
        let path = self.0.join(name);
        std::fs::write(&path, b"{}\n").expect("written");
        File::options()
            .write(true)
            .open(&path)
            .expect("opened")
            .set_modified(SystemTime::now() - Duration::from_secs(age))
            .expect("aged");
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.0).ok();
    }
}

fn now() -> Timestamp {
    SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .expect("after 1970")
        .as_secs_f64()
}

fn later() -> SystemTime {
    SystemTime::now() + Duration::from_secs(5)
}

#[test]
fn only_the_running_files_are_looked_at_again() {
    let dir = Scratch::new("running");
    dir.write("a.jsonl", 0);
    dir.write("b.jsonl", 900);
    dir.write("c.jsonl", 900);
    dir.write("c.meta.json", 0);
    let mut folder = Folder::default();
    let start = now();
    assert_eq!(folder.active(&dir.0, start, later()), 1);
    assert_eq!(folder.statted, 3);
    assert_eq!(folder.active(&dir.0, start + 2.0, later()), 1);
    assert_eq!(folder.statted, 4);
    assert_eq!(folder.active(&dir.0, start + 31.0, later()), 1);
    assert_eq!(folder.statted, 7);
}

#[test]
fn a_quiet_file_that_is_written_again_is_seen_within_the_relook() {
    let dir = Scratch::new("resumed");
    dir.write("a.jsonl", 900);
    let mut folder = Folder::default();
    let start = now();
    assert_eq!(folder.active(&dir.0, start, later()), 0);
    dir.write("a.jsonl", 0);
    assert_eq!(folder.active(&dir.0, start + 31.0, later()), 1);
}

#[test]
fn a_new_a_replaced_and_a_removed_file_are_seen_at_once() {
    let dir = Scratch::new("moves");
    dir.write("a.jsonl", 900);
    let mut folder = Folder::default();
    let start = now();
    assert_eq!(folder.active(&dir.0, start, later()), 0);
    std::thread::sleep(Duration::from_millis(50));
    dir.write("b.jsonl", 0);
    assert_eq!(folder.active(&dir.0, start + 1.0, later()), 1);
    std::thread::sleep(Duration::from_millis(50));
    std::fs::remove_file(dir.0.join("b.jsonl")).expect("removed");
    assert_eq!(folder.active(&dir.0, start + 2.0, later()), 0);
    #[cfg(unix)]
    {
        std::thread::sleep(Duration::from_millis(50));
        dir.write("a.tmp", 0);
        std::fs::rename(dir.0.join("a.tmp"), dir.0.join("a.jsonl")).expect("replaced");
        assert_eq!(folder.active(&dir.0, start + 3.0, later()), 1);
    }
}

#[cfg(unix)]
#[test]
fn a_second_file_at_the_same_moment_is_seen() {
    let dir = Scratch::new("same-moment");
    dir.write("a.jsonl", 0);
    let moment = std::fs::metadata(&dir.0)
        .and_then(|m| m.modified())
        .expect("a time");
    let mut folder = Folder::default();
    assert_eq!(folder.active(&dir.0, now(), moment), 1);
    dir.write("b.jsonl", 0);
    File::open(&dir.0)
        .expect("opened")
        .set_modified(moment)
        .expect("set back");
    assert_eq!(folder.active(&dir.0, now(), moment), 2);
}

#[test]
fn a_subagent_that_writes_again_after_a_two_minute_build_counts_at_the_next_poll() {
    let dir = Scratch::new("build");
    dir.write("a.jsonl", 120);
    let mut folder = Folder::default();
    let start = now();
    assert_eq!(folder.active(&dir.0, start, later()), 0);
    dir.write("a.jsonl", 0);
    assert_eq!(folder.active(&dir.0, start + 2.0, later()), 1);
}

#[cfg(unix)]
#[test]
fn a_folder_that_cannot_be_read_keeps_what_it_had() {
    use std::os::unix::fs::PermissionsExt;
    let dir = Scratch::new("denied");
    dir.write("a.jsonl", 0);
    let mut folder = Folder::default();
    let start = now();
    let unsettled = SystemTime::now();
    assert_eq!(folder.active(&dir.0, start, unsettled), 1);
    let mode = |mode| std::fs::set_permissions(&dir.0, std::fs::Permissions::from_mode(mode));
    mode(0o000).expect("closed");
    let while_closed = folder.active(&dir.0, start + 1.0, later());
    mode(0o700).expect("opened");
    assert_eq!(while_closed, 1);
    dir.write("b.jsonl", 0);
    assert_eq!(folder.active(&dir.0, start + 2.0, later()), 2);
}

#[test]
fn a_missing_folder_has_none() {
    let mut folder = Folder::default();
    let dir = Scratch::new("missing");
    assert_eq!(folder.active(&dir.0.join("none"), now(), later()), 0);
}
