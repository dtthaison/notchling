use super::{local_clone, no_clone, run_git, GIT_SECS};
use notchling_engine::file_edit::is_key_file;
use notchling_locale as t;
use notchling_work::bots::outputs_scan;
use notchling_work::checks::files::rebuilt;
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
const SKIP_NESTED: &str = "--ignore-submodules=dirty";
const STATUS: [&str; 6] = [
    "status",
    "--porcelain=v2",
    "-z",
    "--untracked-files=all",
    "--no-renames",
    SKIP_NESTED,
];
const LINK: &str = "160000";
const DIFF: [&str; 12] = [
    "diff",
    "--cached",
    "--submodule=short",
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
    OffBase,
    Refused(String),
    Unread(String),
    Unsaved(String),
}

impl NotCommitted {
    pub fn why(self) -> String {
        match self {
            NotCommitted::OffBase => t::settings::checks_commit_moved().to_string(),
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
        self.capped(config, args, OUTPUT_MAX)
    }

    fn capped(
        &self,
        config: &[String],
        args: &[&str],
        max: usize,
    ) -> Result<Vec<u8>, NotCommitted> {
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
        let out = run_git(git, GIT_SECS, max)
            .map_err(|why| NotCommitted::Unsaved(format!("git {}: {why}", args[0])))?;
        if out.len() > max {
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

fn head_in_place(git: &Git<'_>, project: &Path) -> Result<Option<String>, NotCommitted> {
    let clone = local_clone(project)
        .ok_or_else(|| NotCommitted::Unsaved(no_clone(&project.display().to_string())))?;
    let real = |at: &Path, said: Option<&str>| -> Option<PathBuf> {
        at.join(said.filter(|s| !s.is_empty())?).canonicalize().ok()
    };
    let said = git.text(&[
        "rev-parse",
        "--show-toplevel",
        "--absolute-git-dir",
        "--git-common-dir",
        "--symbolic-full-name",
        "HEAD",
    ])?;
    let mut lines = said.lines();
    let top = real(git.at, lines.next());
    let own = real(git.at, lines.next());
    let common = real(git.at, lines.next());
    let owner = Git {
        at: &clone,
        env: git.env,
    };
    let shared = owner.text(&["rev-parse", "--git-common-dir"])?;
    let placed = top.is_some()
        && top == git.at.canonicalize().ok()
        && common.is_some()
        && common == real(&clone, shared.lines().next())
        && own.as_deref().and_then(Path::parent)
            == common.map(|dir| dir.join("worktrees")).as_deref();
    let head = lines.next().unwrap_or_default();
    Ok(placed.then(|| head.to_string()))
}

fn has_base(git: &Git<'_>, base: &str) -> Result<bool, NotCommitted> {
    let missing = git.text(&["rev-list", "--count", &format!("HEAD..{base}")])?;
    Ok(missing.trim() == "0")
}

pub fn in_place(project: &Path, folder: &Path, env: Env<'_>) -> Result<bool, String> {
    head_in_place(&Git { at: folder, env }, project)
        .map(|head| head.is_some())
        .map_err(NotCommitted::why)
}

pub fn changed(folder: &Path, env: Env<'_>) -> Result<bool, String> {
    Git { at: folder, env }
        .capped(&[], &STATUS, usize::MAX)
        .map(|out| !out.is_empty())
        .map_err(NotCommitted::why)
}

pub fn untouched(folder: &Path, env: Env<'_>) -> bool {
    let args = [
        "status",
        "--porcelain",
        "-z",
        "--untracked-files=all",
        "--ignored=matching",
        SKIP_NESTED,
    ];
    Git { at: folder, env }.text(&args).is_ok_and(|out| {
        out.split_terminator('\0')
            .all(|entry| entry.strip_prefix("!! ").is_some_and(rebuilt))
    })
}

fn nested(status: &str) -> Option<&str> {
    status.split_terminator('\0').find_map(|row| {
        if let Some(path) = row.strip_prefix("? ") {
            return path.ends_with('/').then_some(path);
        }
        let mut words = row.splitn(9, ' ');
        let link = words.nth(5) == Some(LINK);
        words.nth(2).filter(|_| link)
    })
}

fn repositories(git: &Git<'_>) -> Result<Vec<String>, NotCommitted> {
    let listed = git.capped(&[], &["ls-files", "-s", "-z"], usize::MAX)?;
    let listed = String::from_utf8_lossy(&listed);
    let links = listed
        .split_terminator('\0')
        .filter(|row| row.starts_with(LINK))
        .filter_map(|row| row.split_once('\t'));
    Ok(links
        .map(|(_, path)| path)
        .filter(|path| git.at.join(path).join(".git").symlink_metadata().is_ok())
        .map(|path| format!(":(exclude,top,literal){path}"))
        .collect())
}

fn env_file(path: &str) -> bool {
    let name = path.rsplit('/').next().unwrap_or(path).to_lowercase();
    let env = name.starts_with(".env.") || name.ends_with(".env");
    env && !PUBLIC_ENDS.iter().any(|end| name.ends_with(end))
}

#[derive(Default)]
struct Patched {
    path: String,
    added: String,
    removed: String,
}

fn patched(patch: &str) -> Vec<Patched> {
    let mut files: Vec<Patched> = Vec::new();
    let mut in_hunk = false;
    for line in patch.lines() {
        if line.starts_with("diff --git ") {
            in_hunk = false;
            files.push(Patched::default());
        } else if line.starts_with("@@ ") {
            in_hunk = true;
        } else if let Some(file) = files.last_mut() {
            if let Some(line) = line.strip_prefix('+').filter(|_| in_hunk) {
                file.added.push_str(line);
                file.added.push('\n');
            } else if let Some(line) = line.strip_prefix('-').filter(|_| in_hunk) {
                file.removed.push_str(line.trim());
                file.removed.push('\n');
            } else if let Some(name) = line.strip_prefix("+++ ").filter(|_| !in_hunk) {
                let name = name.trim_end_matches('\t').trim_matches('"');
                file.path = name.strip_prefix("b/").unwrap_or(name).to_string();
            }
        }
    }
    files
}

impl Patched {
    fn held(&self, value: &str) -> bool {
        let value = value.lines().map(str::trim).collect::<Vec<_>>().join("\n");
        let goes_on = |c: Option<char>| c.is_some_and(|c| c.is_alphanumeric() || "_-".contains(c));
        self.removed.match_indices(&value).any(|(at, _)| {
            !goes_on(self.removed[..at].chars().next_back())
                && !goes_on(self.removed[at + value.len()..].chars().next())
        })
    }

    fn new_secret(&self) -> bool {
        outputs_scan::secrets(&self.added).any(|value| !self.held(value))
    }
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
    for file in patched(&patch) {
        if file.new_secret() && !found.contains(&file.path) {
            found.push(file.path);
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
    let unread = |failed| match failed {
        NotCommitted::Unsaved(why) => NotCommitted::Unread(why),
        other => other,
    };
    let moved = || NotCommitted::Refused(t::settings::checks_commit_moved().to_string());
    let head = head_in_place(&git, work.project).map_err(unread)?;
    if head != Some(format!("refs/heads/{}", work.branch)) {
        return Err(moved());
    }
    if let Some(base) = work.base {
        if !has_base(&git, base).map_err(unread)? {
            return Err(NotCommitted::OffBase);
        }
    }
    let changed = git.text(&STATUS).map_err(unread)?;
    if changed.is_empty() {
        return Ok(());
    }
    if work.base.is_none() {
        return Err(moved());
    }
    if let Some(path) = nested(&changed) {
        let why = t::settings::checks_commit_nested(path);
        return Err(NotCommitted::Refused(why));
    }
    let skipped = repositories(&git)?;
    let mut add = vec!["add", "-A", "--", "."];
    add.extend(skipped.iter().map(String::as_str));
    git.bytes(&[], &add)?;
    let saved = save(&git, work.message);
    if saved.is_err() {
        let _ = git.bytes(&[], &["reset", "-q"]);
    }
    saved
}

#[cfg(all(test, unix))]
#[path = "worktree_commit_tests.rs"]
mod tests;

#[cfg(all(test, unix))]
#[path = "worktree_untrusted_tests.rs"]
pub(crate) mod untrusted_tests;
