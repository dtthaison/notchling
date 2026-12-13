use super::{copied_back, copy_session};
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

#[test]
fn turns_that_stayed_in_the_private_home_are_told_apart_and_said() {
    use crate::delegate::options::Tool;
    use crate::delegate::outcome::{from_json, render, to_json, Outcome};
    let root = root("kept");
    let (shared, private) = (root.join("shared"), root.join("private"));
    assert!(
        !copied_back(&private, &shared, ID),
        "the session's file isn't in the private home"
    );
    put(&private, "one two", 30);
    assert!(copied_back(&private, &shared, ID));
    assert_eq!(read(&shared), "one two");
    put(&shared, "one two", 10);
    assert!(
        copied_back(&private, &shared, ID),
        "the newer copy has them"
    );
    put(&shared, "one four", 10);
    assert!(!copied_back(&private, &shared, ID));
    assert_eq!(read(&shared), "one four", "the newer copy is kept");
    put(&shared, "one twO", 10);
    assert!(
        !copied_back(&private, &shared, ID),
        "the same length, other turns"
    );
    let long = "a".repeat(70_000);
    put(&private, &long, 30);
    put(&shared, &format!("{}b", &long[1..]), 10);
    assert!(
        !copied_back(&private, &shared, ID),
        "a difference past the first 64 KB"
    );
    put(&shared, &long, 10);
    assert!(copied_back(&private, &shared, ID));
    put(&private, "one two", 30);
    put(&shared, "one two", 10);
    fs::File::options()
        .write(true)
        .open(shared.join(DAY).join(NAME))
        .unwrap()
        .set_len(4)
        .unwrap();
    assert!(!copied_back(&private, &shared, ID), "a shorter copy");
    let _ = fs::remove_dir_all(&root);

    let mut out = Outcome::new(Tool::Codex);
    out.warnings
        .push(notchling_locale::delegate::codex_session_not_copied().into());
    let back = from_json(&to_json(&out)).unwrap();
    assert_eq!(back.warnings, out.warnings);
    assert!(render(&back).contains(&out.warnings[0]));
    assert_eq!(back.exit_code(), 0);
}
