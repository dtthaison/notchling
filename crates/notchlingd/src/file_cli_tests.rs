use super::*;
use std::path::PathBuf;

fn words(list: &[&str]) -> Vec<String> {
    list.iter().map(|w| w.to_string()).collect()
}

#[test]
fn edit_request_takes_a_path_and_a_reason() {
    let cwd = std::env::temp_dir().join("work");
    let (body, scanned) = body(
        &words(&[
            "edit-request",
            ".env",
            "--reason",
            "set the key",
            "--no-wait",
        ]),
        &cwd,
    )
    .unwrap();
    assert_eq!(body["path"], cwd.join(".env").to_string_lossy().as_ref());
    assert_eq!(body["consent"]["reason"], "set the key");
    assert!(!scanned.flags.wait);
    let absolute = std::env::temp_dir().join("a").join("b.toml");
    let shown = absolute.to_string_lossy().into_owned();
    let (body, _) = body_of(&["edit-request", &shown, "--reason", "x", "--dry-run"]);
    assert_eq!(body["path"], shown.as_str());
    assert_eq!(body["dryRun"], true);
}

fn body_of(list: &[&str]) -> (Value, Scanned) {
    body(&words(list), Path::new("/work")).unwrap()
}

#[test]
fn edit_request_needs_one_path_and_a_reason() {
    let cwd = PathBuf::from("/work");
    assert!(body(&words(&["edit-request", "a.txt"]), &cwd).is_err());
    assert!(body(&words(&["edit-request", "--reason", "x"]), &cwd).is_err());
    assert!(body(&words(&["edit-request", "a", "b", "--reason", "x"]), &cwd).is_err());
    assert!(body(&words(&["edit", "a", "--reason", "x"]), &cwd).is_err());
}
