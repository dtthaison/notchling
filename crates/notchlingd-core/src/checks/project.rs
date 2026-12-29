use notchling_work::checks::config::CONFIG_PATH;
use notchling_work::checks::repo;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::mpsc;
use std::time::Duration;

pub const TREE_DEADLINE: Duration = Duration::from_secs(5);

pub fn project_of(cwd: &Path) -> Option<PathBuf> {
    let mut at = std::fs::canonicalize(cwd).ok()?;
    loop {
        if at.join(CONFIG_PATH).is_file() {
            return Some(at);
        }
        if std::fs::symlink_metadata(at.join(".git")).is_ok_and(|m| m.is_file()) {
            let main = repo::main_root(&at).map(|m| std::fs::canonicalize(&m).unwrap_or(m));
            if main.is_some_and(|m| m != at) {
                return None;
            }
        }
        if !at.pop() {
            return None;
        }
    }
}

pub fn repo_or_dir(cwd: &Path, stop_at: &[PathBuf]) -> Option<PathBuf> {
    let start = std::fs::canonicalize(cwd).ok()?;
    let mut at = start.clone();
    loop {
        if stop_at.iter().any(|s| s == &at) || at.parent().is_none() {
            return Some(start);
        }
        if at.join(".git").exists() {
            return Some(at);
        }
        if !at.pop() {
            return Some(start);
        }
    }
}

pub fn git(root: &Path, args: &[&str]) -> Option<Vec<u8>> {
    let mut child = Command::new("git")
        .arg("-C")
        .arg(root)
        .args(args)
        .env("GIT_OPTIONAL_LOCKS", "0")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let mut out = child.stdout.take()?;
    let (send, recv) = mpsc::channel();
    std::thread::spawn(move || {
        let mut bytes = Vec::new();
        let read = out.read_to_end(&mut bytes).map(|_| bytes);
        let _ = send.send(read);
    });
    let Ok(Ok(bytes)) = recv.recv_timeout(TREE_DEADLINE) else {
        let _ = child.kill();
        let _ = child.wait();
        return None;
    };
    let status = child.wait().ok()?;
    status.success().then_some(bytes)
}

pub fn git_lines(root: &Path, args: &[&str]) -> Option<Vec<String>> {
    let out = git(root, args)?;
    Some(
        String::from_utf8_lossy(&out)
            .lines()
            .map(str::trim)
            .filter(|line| !line.is_empty())
            .map(str::to_owned)
            .collect(),
    )
}
