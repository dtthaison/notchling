use super::*;
use std::process::Command;

fn git(dir: &Path, args: &[&str]) -> String {
    let out = Command::new("git")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_AUTHOR_NAME", "t")
        .env("GIT_AUTHOR_EMAIL", "t@example.com")
        .env("GIT_COMMITTER_NAME", "t")
        .env("GIT_COMMITTER_EMAIL", "t@example.com")
        .arg("-C")
        .arg(dir)
        .args(args)
        .output()
        .unwrap();
    assert!(out.status.success(), "{args:?}");
    String::from_utf8_lossy(&out.stdout).trim().to_string()
}

fn write(dir: &Path, name: &str, body: &str) {
    let path = dir.join(name);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, body).unwrap();
}

#[test]
fn a_real_range_counts_files_lines_and_added_paths() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    git(root, &["init", "-q", "-b", "main"]);
    write(root, "src/a.rs", "one\ntwo\n");
    write(root, "Cargo.lock", "lock\n");
    git(root, &["add", "-A"]);
    git(root, &["commit", "-qm", "base"]);
    let base = git(root, &["rev-parse", "HEAD"]);
    git(root, &["checkout", "-qb", "feature"]);
    write(root, "src/a.rs", "one\ntwo\nthree\n");
    write(root, "src/b.rs", "new\nfile\n");
    write(root, "Cargo.lock", "lock\nmore\nlines\n");
    git(root, &["add", "-A"]);
    git(root, &["commit", "-qm", "change"]);
    let head = git(root, &["rev-parse", "HEAD"]);
    let stat = GitDiffs.stat(root, &base, &head).unwrap();
    assert_eq!(stat.files, 2);
    assert_eq!(stat.lines, 3);
    assert_eq!(stat.added, vec!["src/b.rs".to_string()]);
    assert!(stat.paths.contains(&"Cargo.lock".to_string()));
    assert!(stat.diff.contains("+three"));
}

#[test]
fn an_unknown_ref_fails_as_git() {
    let dir = tempfile::tempdir().unwrap();
    git(dir.path(), &["init", "-q", "-b", "main"]);
    let err = GitDiffs.stat(dir.path(), "nope", "nada").unwrap_err();
    assert_eq!(err.reason, "git");
}

#[test]
fn generated_locale_modules_are_excluded_from_diff_size() {
    assert!(!counted("crates/locale/src/generated/mac_chat.rs"));
    assert!(counted("crates/locale/src/format.rs"));
}
