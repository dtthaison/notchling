use super::check_names::Unverifiable;
use std::io::Read;
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

pub const WATCHED: [&str; 3] = [
    ".github/workflows",
    ".notchling/delivery.json",
    ".notchling/checks.json",
];
pub const DEADLINE: Duration = Duration::from_secs(5);

pub trait Git: Send + Sync {
    fn run(&self, folder: &Path, args: &[&str]) -> Option<String>;
}

pub struct RealGit {
    pub deadline: Duration,
}

impl Default for RealGit {
    fn default() -> Self {
        RealGit { deadline: DEADLINE }
    }
}

impl Git for RealGit {
    fn run(&self, folder: &Path, args: &[&str]) -> Option<String> {
        let mut child = Command::new("git")
            .arg("-C")
            .arg(folder)
            .args(args)
            .env("GIT_OPTIONAL_LOCKS", "0")
            .env("GIT_TERMINAL_PROMPT", "0")
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .ok()?;
        let Some(mut stdout) = child.stdout.take() else {
            let _ = child.kill();
            let _ = child.wait();
            return None;
        };
        let reader = std::thread::spawn(move || {
            let mut text = String::new();
            stdout.read_to_string(&mut text).ok().map(|_| text)
        });
        let start = Instant::now();
        let status = loop {
            match child.try_wait() {
                Ok(Some(status)) => break Some(status),
                Ok(None) if start.elapsed() < self.deadline => {
                    std::thread::sleep(Duration::from_millis(10));
                }
                _ => {
                    let _ = child.kill();
                    let _ = child.wait();
                    break None;
                }
            }
        };
        let text = reader.join().ok().flatten();
        if status?.success() {
            text
        } else {
            None
        }
    }
}

#[derive(Clone, Debug)]
pub struct FakeGit {
    pub status: Option<String>,
    pub branch: Option<String>,
    pub remote: Option<String>,
    pub head: Option<String>,
}

impl FakeGit {
    pub fn clean(branch: &str) -> FakeGit {
        FakeGit {
            status: Some(String::new()),
            branch: Some(format!("{branch}\n")),
            remote: Some("0123abcd\n".to_string()),
            head: Some("0123abcd\n".to_string()),
        }
    }
}

impl Git for FakeGit {
    fn run(&self, _folder: &Path, args: &[&str]) -> Option<String> {
        match args.first().copied() {
            Some("status") => self.status.clone(),
            Some("symbolic-ref") => self.branch.clone(),
            Some("rev-parse") if args.last() == Some(&"HEAD") => self.head.clone(),
            Some("rev-parse") => self.remote.clone(),
            _ => None,
        }
    }
}

fn line(text: Option<String>) -> Option<String> {
    text.map(|text| text.trim().to_string())
        .filter(|text| !text.is_empty())
}

pub fn checkout_state(git: &dyn Git, root: &Path, default: &str) -> Result<(), Unverifiable> {
    let mut args = vec!["status", "--porcelain", "--untracked-files=all", "--"];
    args.extend(WATCHED);
    let status = git.run(root, &args).ok_or(Unverifiable::GitFailed)?;
    if let Some(changed) = status.lines().find(|row| !row.trim().is_empty()) {
        let file = changed.get(3..).unwrap_or(changed).trim().trim_matches('"');
        return Err(Unverifiable::LocalChanges {
            file: file.to_string(),
        });
    }
    let branch = line(git.run(root, &["symbolic-ref", "--quiet", "--short", "HEAD"]))
        .unwrap_or_else(|| "HEAD".to_string());
    if branch != default {
        return Err(Unverifiable::NotDefaultBranch {
            branch,
            default: default.to_string(),
        });
    }
    let remote_ref = format!("refs/remotes/origin/{default}");
    let remote = line(git.run(root, &["rev-parse", "--verify", "--quiet", &remote_ref])).ok_or(
        Unverifiable::NoRemoteBranch {
            default: default.to_string(),
        },
    )?;
    let head = line(git.run(root, &["rev-parse", "--verify", "--quiet", "HEAD"]))
        .ok_or(Unverifiable::GitFailed)?;
    if head != remote {
        return Err(Unverifiable::NotPushed {
            default: default.to_string(),
        });
    }
    Ok(())
}
