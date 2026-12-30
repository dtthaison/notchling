use super::{local_clone, no_clone, run_git, GIT_SECS};
use notchling_engine::file_edit::is_key_file;
use notchling_locale as t;
use notchling_work::bots::outputs_scan::has_secret;
use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::process::Command;

const OUTPUT_MAX: usize = 16 * 1024 * 1024;
const FILES_NAMED: usize = 3;
const NO_USER: [(&str, &str); 2] = [
    ("user.name", "Notchling"),
    ("user.email", "checks@notchling.invalid"),
];
const QUIET: [&str; 7] = [
    "core.hooksPath=/dev/null",
    "core.fsmonitor=false",
    "core.quotePath=false",
    "core.safecrlf=false",
    "commit.gpgsign=false",
    "gc.auto=0",
    "maintenance.auto=false",
];
const DIFF: [&str; 11] = [
    "diff",
    "--cached",
    "-U0",
    "--text",
    "--no-renames",
    "--no-ext-diff",
    "--no-textconv",
    "--no-color",
    "--src-prefix=a/",
    "--dst-prefix=b/",
    "HEAD",
];
const PUBLIC_ENDS: [&str; 4] = [".example", ".sample", ".template", ".dist"];

pub struct Work<'a> {
    pub project: &'a Path,
    pub folder: &'a Path,
    pub branch: &'a str,
    pub base: Option<&'a str>,
    pub message: &'a str,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NotCommitted {
    Refused(String),
    Unread(String),
    Unsaved(String),
}

impl NotCommitted {
    pub fn why(self) -> String {
        match self {
            NotCommitted::Refused(why) | NotCommitted::Unread(why) | NotCommitted::Unsaved(why) => {
                why
            }
        }
    }
}

pub type Env<'a> = &'a [(&'a str, &'a OsStr)];

struct Git<'a> {
    at: &'a Path,
    env: Env<'a>,
}

fn redirects(name: &OsStr) -> bool {
    let name = name.to_string_lossy();
    name.starts_with("GIT_") && !name.starts_with("GIT_CONFIG") && name != "GIT_EXEC_PATH"
}

impl Git<'_> {
    fn bytes(&self, config: &[String], args: &[&str]) -> Result<Vec<u8>, NotCommitted> {
        let mut git = Command::new("git");
        for (name, _) in std::env::vars_os().filter(|(name, _)| redirects(name)) {
            git.env_remove(name);
        }
        git.arg("-C").arg(self.at);
        for pair in QUIET
            .iter()
            .copied()
            .chain(config.iter().map(String::as_str))
        {
            git.args(["-c", pair]);
        }
        git.args(args)
            .env("GIT_TERMINAL_PROMPT", "0")
            .env("GIT_EDITOR", ":")
            .envs(self.env.iter().copied());
        let out = run_git(git, GIT_SECS, OUTPUT_MAX)
            .map_err(|why| NotCommitted::Unsaved(format!("git {}: {why}", args[0])))?;
        if out.len() > OUTPUT_MAX {
            let why = t::settings::checks_commit_too_big().to_string();
            return Err(NotCommitted::Refused(why));
        }
        Ok(out)
    }

    fn text(&self, args: &[&str]) -> Result<String, NotCommitted> {
        let out = self.bytes(&[], args)?;
        Ok(String::from_utf8_lossy(&out).into_owned())
    }
}

fn in_its_own_place(git: &Git<'_>, work: &Work<'_>) -> Result<bool, NotCommitted> {
    let Some(base) = work.base else {
        return Ok(false);
    };
    let clone = local_clone(work.project)
        .ok_or_else(|| NotCommitted::Unsaved(no_clone(&work.project.display().to_string())))?;
    let real = |at: &Path, said: Option<&str>| -> Option<PathBuf> {
        at.join(said.filter(|s| !s.is_empty())?).canonicalize().ok()
    };
    let said = git.text(&[
        "rev-parse",
        "--show-toplevel",
        "--git-common-dir",
        "--symbolic-full-name",
        "HEAD",
    ])?;
    let mut lines = said.lines();
    let top = real(work.folder, lines.next());
    let common = real(work.folder, lines.next());
    let head = lines.next();
    let owner = Git {
        at: &clone,
        env: git.env,
    };
    let shared = owner.text(&["rev-parse", "--git-common-dir"])?;
    let placed = top.is_some()
        && top == work.folder.canonicalize().ok()
        && common.is_some()
        && common == real(&clone, shared.lines().next())
        && head == Some(&format!("refs/heads/{}", work.branch));
    if !placed {
        return Ok(false);
    }
    let missing = git.text(&["rev-list", "--count", &format!("HEAD..{base}")])?;
    Ok(missing.trim() == "0")
}

fn env_file(path: &str) -> bool {
    let name = path.rsplit('/').next().unwrap_or(path).to_lowercase();
    let env = name.starts_with(".env.") || name.ends_with(".env");
    env && !PUBLIC_ENDS.iter().any(|end| name.ends_with(end))
}

fn added(patch: &str) -> Vec<(String, String)> {
    let mut files: Vec<(String, String)> = Vec::new();
    let mut in_hunk = false;
    for line in patch.lines() {
        if line.starts_with("diff --git ") {
            in_hunk = false;
            files.push((String::new(), String::new()));
        } else if line.starts_with("@@ ") {
            in_hunk = true;
        } else if let Some((path, text)) = files.last_mut() {
            if let Some(line) = line.strip_prefix('+').filter(|_| in_hunk) {
                text.push_str(line);
                text.push('\n');
            } else if let Some(name) = line.strip_prefix("+++ ").filter(|_| !in_hunk) {
                let name = name.trim_end_matches('\t').trim_matches('"');
                *path = name.strip_prefix("b/").unwrap_or(name).to_string();
            }
        }
    }
    files
}

fn secrets(git: &Git<'_>) -> Result<Vec<String>, NotCommitted> {
    let new = [
        "diff",
        "--cached",
        "--name-only",
        "-z",
        "--no-renames",
        "--diff-filter=A",
        "HEAD",
    ];
    let mut found: Vec<String> = git
        .text(&new)?
        .split_terminator('\0')
        .filter(|path| env_file(path) || is_key_file(Path::new(path)))
        .map(str::to_string)
        .collect();
    let patch = git.text(&DIFF)?;
    for (path, text) in added(&patch) {
        if has_secret(&text) && !found.contains(&path) {
            found.push(path);
        }
    }
    Ok(found)
}

fn save(git: &Git<'_>, message: &str) -> Result<(), NotCommitted> {
    let staged = git.bytes(&[], &["diff", "--cached", "--name-only", "-z", "HEAD"])?;
    if staged.is_empty() {
        return Ok(());
    }
    let mut found = secrets(git)?;
    if !found.is_empty() {
        found.truncate(FILES_NAMED);
        let why = t::settings::checks_commit_secret(&found.join(", "));
        return Err(NotCommitted::Refused(why));
    }
    let mut user = Vec::new();
    for (key, fallback) in NO_USER {
        let set = git.text(&["config", "--default", "", "--get", key])?;
        if set.trim().is_empty() {
            user.push(format!("{key}={fallback}"));
        }
    }
    git.bytes(&user, &["commit", "-q", "-m", message])
        .map(|_| ())
}

pub fn commit(work: &Work<'_>, env: Env<'_>) -> Result<(), NotCommitted> {
    let git = Git {
        at: work.folder,
        env,
    };
    let status = ["status", "--porcelain", "--untracked-files=all"];
    let changed = git.bytes(&[], &status).map_err(|failed| match failed {
        NotCommitted::Unsaved(why) => NotCommitted::Unread(why),
        other => other,
    })?;
    if changed.is_empty() {
        return Ok(());
    }
    if !in_its_own_place(&git, work)? {
        let why = t::settings::checks_commit_moved().to_string();
        return Err(NotCommitted::Refused(why));
    }
    git.bytes(&[], &["add", "-A"])?;
    let saved = save(&git, work.message);
    if saved.is_err() {
        let _ = git.bytes(&[], &["reset", "-q"]);
    }
    saved
}

#[cfg(all(test, unix))]
#[path = "worktree_commit_tests.rs"]
mod tests;
