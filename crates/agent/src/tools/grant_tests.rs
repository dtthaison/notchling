use super::{grant_below, ONCE};

fn on_windows(path: &str) -> String {
    grant_below("Write", path, |c| c == '/' || c == '\\')
}

#[test]
fn a_yes_for_one_windows_folder_covers_that_folder_only() {
    assert_eq!(on_windows(r"src\a.rs"), "Write:src");
    assert_eq!(on_windows(r"src/deep\..\b.rs"), "Write:src");
    assert_eq!(on_windows("a.rs"), "Write:.");
    assert_eq!(on_windows(r"C:\work\src\a.rs"), "Write:C:/work/src");
    assert_ne!(on_windows(r"C:\work\a.rs"), on_windows(r"C:\other\a.rs"));
}

#[test]
fn a_hidden_windows_folder_is_asked_about_each_time() {
    for path in [r".git\hooks\pre-commit", r"src\.git\config", r"C:\w\.env"] {
        assert!(on_windows(path).starts_with(ONCE), "{path}");
    }
}
