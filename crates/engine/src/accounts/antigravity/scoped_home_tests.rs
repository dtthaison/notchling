use super::*;
use crate::accounts::antigravity::login::{fake_email_login, fake_login};
use std::os::unix::fs::PermissionsExt;

fn data_dir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("nl-scoped-{tag}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn mode(path: &Path) -> u32 {
    fs::metadata(path).unwrap().permissions().mode() & 0o777
}

#[test]
fn the_folder_and_its_parts_are_private() {
    let data = data_dir("modes");
    let home = ScopedHome::create(&data).unwrap();
    for path in [
        data.join(FOLDER),
        home.root().to_path_buf(),
        home.home(),
        home.work(),
        home.root().join("tmp"),
        home.root().join("bin"),
    ] {
        assert_eq!(mode(&path), 0o700, "{}", path.display());
    }
    let _ = fs::remove_dir_all(&data);
}

#[test]
fn a_login_is_staged_as_a_private_file_and_read_back() {
    let data = data_dir("stage");
    let home = ScopedHome::create(&data).unwrap();
    let saved = fake_login("1", "a@example.com", "t1");
    home.stage(&saved).unwrap();
    let first = home.home().join(TOKEN_FILES[0]);
    let second = home.home().join(TOKEN_FILES[1]);
    assert_eq!(mode(&first), 0o600);
    assert_eq!(mode(&second), 0o600);
    assert_eq!(mode(first.parent().unwrap()), 0o700);
    let tokens = home.tokens();
    assert_eq!(tokens.names.len(), 2);
    assert_eq!(tokens.texts, vec![saved.clone(), saved.clone()]);
    let _ = fs::remove_dir_all(&data);
}

#[test]
fn a_login_without_an_id_token_gets_one_file() {
    let data = data_dir("one");
    let home = ScopedHome::create(&data).unwrap();
    home.stage(&fake_email_login("a@example.com", "t")).unwrap();
    assert_eq!(home.tokens().names, vec![TOKEN_FILES[0]]);
    let _ = fs::remove_dir_all(&data);
}

#[test]
fn the_environment_is_an_allowlist() {
    let data = data_dir("env");
    let home = ScopedHome::create(&data).unwrap();
    let inherited = |name: &str| match name {
        "LANG" => Some("en_US.UTF-8".to_string()),
        "HTTPS_PROXY" => Some("http://p:1".to_string()),
        "NO_PROXY" => Some(String::new()),
        "GEMINI_API_KEY" => Some("leak".to_string()),
        "HOME" => Some("/Users/real".to_string()),
        _ => None,
    };
    let env = home.env(&inherited);
    let names: Vec<_> = env.iter().map(|(k, _)| k.as_str()).collect();
    assert!(!names.contains(&"GEMINI_API_KEY"));
    assert!(!names.contains(&"NO_PROXY"), "empty values are dropped");
    let get = |k: &str| env.iter().find(|(n, _)| n == k).map(|(_, v)| v.clone());
    assert_eq!(
        get("HOME"),
        Some(home.home().to_string_lossy().into_owned())
    );
    assert_eq!(get("SSH_TTY").as_deref(), Some("notchling-refresh"));
    assert_eq!(get("LANG").as_deref(), Some("en_US.UTF-8"));
    assert_eq!(get("HTTPS_PROXY").as_deref(), Some("http://p:1"));
    assert_eq!(get("AGY_CLI_DISABLE_AUTO_UPDATE").as_deref(), Some("true"));
    assert!(get("PATH")
        .unwrap()
        .starts_with(home.root().join("bin").to_str().unwrap()));
    let _ = fs::remove_dir_all(&data);
}

#[test]
fn the_browser_stubs_record_a_call_and_fail() {
    let data = data_dir("stub");
    let home = ScopedHome::create(&data).unwrap();
    assert!(!home.browser_called());
    let status = std::process::Command::new(home.root().join("bin/open"))
        .arg("https://example.com")
        .status()
        .unwrap();
    assert_eq!(status.code(), Some(1));
    assert!(home.browser_called());
    let _ = fs::remove_dir_all(&data);
}

#[test]
fn dropping_removes_the_folder() {
    let data = data_dir("drop");
    let root = {
        let home = ScopedHome::create(&data).unwrap();
        home.stage(&fake_login("1", "a@example.com", "t")).unwrap();
        home.root().to_path_buf()
    };
    assert!(!root.exists());
    assert!(data.join(FOLDER).exists());
    let _ = fs::remove_dir_all(&data);
}

#[test]
fn a_sweep_removes_what_a_crash_left_behind() {
    let data = data_dir("sweep");
    let kept = ScopedHome::create(&data).unwrap();
    let left = kept.root().to_path_buf();
    std::mem::forget(kept);
    fs::write(data.join(FOLDER).join("stray"), "x").unwrap();
    assert_eq!(sweep(&data), 2);
    assert!(!left.exists());
    assert_eq!(sweep(&data), 0);
    assert_eq!(sweep(&data.join("missing")), 0);
    let _ = fs::remove_dir_all(&data);
}

#[test]
fn two_folders_never_share_a_name() {
    let data = data_dir("names");
    let a = ScopedHome::create(&data).unwrap();
    let b = ScopedHome::create(&data).unwrap();
    assert_ne!(a.root(), b.root());
    let _ = fs::remove_dir_all(&data);
}

#[test]
fn a_folder_that_is_already_gone_needs_no_retry() {
    let data = data_dir("gone");
    let home = ScopedHome::create(&data).unwrap();
    let root = home.root().to_path_buf();
    drop(home);
    let cleanup = clear(&root);
    assert!(!cleanup.retried && !cleanup.left_behind);
    let _ = fs::remove_dir_all(&data);
}

#[test]
fn a_leftover_folder_is_removed_once_more_and_reported_if_it_stays() {
    let data = data_dir("retry");
    let home = ScopedHome::create(&data).unwrap();
    let root = home.root().to_path_buf();
    std::mem::forget(home);
    let mut calls = 0;
    let stuck = clear_with(&root, |_| {
        calls += 1;
        Err(io::Error::other("busy"))
    });
    assert_eq!(calls, 1);
    assert!(stuck.retried && stuck.left_behind);
    let freed = clear(&root);
    assert!(freed.retried && !freed.left_behind);
    assert!(!root.exists());
    let _ = fs::remove_dir_all(&data);
}
