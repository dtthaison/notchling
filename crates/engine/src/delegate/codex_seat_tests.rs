use super::copy_session;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

const ID: &str = "019e-s1";
const DAY: &str = "sessions/2026/12/12";
const NAME: &str = "rollout-2026-12-12T01-02-03-019e-s1.jsonl";

fn root(tag: &str) -> PathBuf {
    let root = std::env::temp_dir().join(format!("nl-codex-seat-{tag}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    fs::create_dir_all(root.join("shared")).unwrap();
    fs::create_dir_all(root.join("private")).unwrap();
    root
}

fn put(home: &Path, text: &str, age: u64) {
    let dir = home.join(DAY);
    fs::create_dir_all(&dir).unwrap();
    let path = dir.join(NAME);
    fs::write(&path, text).unwrap();
    fs::File::options()
        .write(true)
        .open(&path)
        .unwrap()
        .set_modified(SystemTime::now() - Duration::from_secs(age))
        .unwrap();
}

fn read(home: &Path) -> String {
    fs::read_to_string(home.join(DAY).join(NAME)).unwrap()
}

#[test]
fn the_private_turns_go_back_to_the_shared_home_and_the_newer_copy_seeds_a_run() {
    let root = root("both-ways");
    let (shared, private) = (root.join("shared"), root.join("private"));
    put(&shared, "one", 60);
    copy_session(&shared, &private, ID, true).unwrap();
    assert_eq!(read(&private), "one");
    put(&private, "one two", 30);
    copy_session(&private, &shared, ID, false).unwrap();
    assert_eq!(read(&shared), "one two");
    put(&private, "one two three", 20);
    put(&shared, "one two", 40);
    copy_session(&shared, &private, ID, true).unwrap();
    assert_eq!(read(&private), "one two three");
    put(&shared, "one two four", 10);
    copy_session(&shared, &private, ID, true).unwrap();
    assert_eq!(read(&private), "one two four");
    assert!(fs::read_dir(private.join(DAY)).unwrap().all(|entry| !entry
        .unwrap()
        .file_name()
        .to_string_lossy()
        .ends_with(".part")));
    let _ = fs::remove_dir_all(&root);
}
