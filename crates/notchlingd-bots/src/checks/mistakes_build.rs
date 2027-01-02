use crate::bots_first_asks::{clock, on_job, FirstAsks, Said};
use crate::bots_review_real::MakeDeps;
use crate::bots_tool_free::never_started;
use crate::cluster_dispatch_delegate::DelegateRunner;
use notchling_engine::delegate::deps::Deps;
use notchling_engine::delegate::outcome::from_json;
use notchling_engine::delegate::role_models::{self, Found};
use notchling_locale as t;
use notchling_work::checks::files::{kept_path, Files, Listing, Tally, MAX_READ};
use notchling_work::checks::ledger::{branch_for, BuildState, Builder, Ledger, Row};
use std::cell::RefCell;
use std::collections::BTreeSet;
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::atomic::AtomicBool;
use std::sync::mpsc::{channel, Receiver};
use std::sync::{Arc, Mutex, OnceLock};
use std::thread::JoinHandle;

#[path = "worktree_commit.rs"]
pub mod commit;

use commit::{NotCommitted, Work};

pub const WORKTREES: &str = "checks/worktrees";
pub const ROLE: &str = "code";
pub const TOOLS: [&str; 3] = ["codex", "agy", "claude"];
const MAX_JOBS: usize = 16;

pub type Pick = (String, String, String);

pub trait Picker: Send + Sync {
    fn picks(&self, role: &str) -> Vec<Pick>;
    fn with_room(&self, role: &str) -> Result<Vec<Pick>, String> {
        Ok(self.picks(role))
    }
    fn first_ask(&self, _role: &str) -> Vec<String> {
        Vec::new()
    }
    fn started(&self) {}
    fn turned_off(&self) -> bool {
        false
    }
    fn off(&self) -> Vec<(String, String)> {
        Vec::new()
    }
}

pub struct PoolPicker {
    make: MakeDeps,
    pooled: MakeDeps,
    asks: FirstAsks,
}

pub fn build_of(project: &str, fingerprint: &str) -> String {
    format!("build {project} {fingerprint}")
}

impl PoolPicker {
    pub fn new(
        layout: &crate::layout::Layout,
        folders: notchling_engine::delegate::real::Folders,
    ) -> PoolPicker {
        let (layout, own) = (layout.clone(), folders.clone());
        PoolPicker::with_deps(
            Arc::new(move |stop| notchling_engine::delegate::real::deps(&own, stop)),
            Arc::new(move |stop| crate::delegate_cli::pool_deps(&layout, &folders, stop)),
        )
    }

    pub fn with_deps(make: MakeDeps, pooled: MakeDeps) -> PoolPicker {
        PoolPicker {
            make,
            pooled,
            asks: FirstAsks::default(),
        }
    }
}

impl Picker for PoolPicker {
    fn picks(&self, role: &str) -> Vec<Pick> {
        let deps = (self.make)(Arc::new(std::sync::atomic::AtomicBool::new(false)));
        let roles = notchling_engine::catalog::roles::Roles::load(deps.catalog_file.as_deref());
        let ask = |deps: &Deps| Said::of(role, deps, role_models::find(role, &roles, deps));
        self.asks.asking(role, &deps, ask).plain()
    }

    fn with_room(&self, role: &str) -> Result<Vec<Pick>, String> {
        let deps = (self.pooled)(Arc::new(std::sync::atomic::AtomicBool::new(false)));
        let roles = notchling_engine::catalog::roles::Roles::load(deps.catalog_file.as_deref());
        let mut room = Ok(Vec::new());
        self.asks.asking(role, &deps, |deps| {
            let mut found = Found::default();
            (room, found.waits) = role_models::room::ask_with_room(role, &roles, deps);
            found.picks = room.clone().unwrap_or_default();
            Said::of(role, deps, found)
        });
        room.map_err(|why| t::settings::checks_upgrades_no_room(&why.join("; ")))
    }

    fn first_ask(&self, role: &str) -> Vec<String> {
        let now = clock(&(self.make)(Arc::new(AtomicBool::new(false))));
        self.asks.flags(role, now)
    }

    fn started(&self) {
        self.asks.starts();
    }

    fn turned_off(&self) -> bool {
        let deps = (self.make)(Arc::new(std::sync::atomic::AtomicBool::new(false)));
        notchling_engine::delegate::switches::all_off(&deps)
    }

    fn off(&self) -> Vec<(String, String)> {
        use notchling_engine::delegate::switches::{off_tools, refusal};
        let deps = (self.make)(Arc::new(std::sync::atomic::AtomicBool::new(false)));
        let tools = off_tools(&deps).into_iter();
        tools
            .map(|tool| (tool.raw().to_string(), refusal(tool)))
            .collect()
    }
}

fn with_off(picker: &dyn Picker, tool: Option<&str>, why: String) -> String {
    let off = picker.off().into_iter();
    let named = off.filter(|(name, _)| tool.is_none_or(|want| want == name));
    let mut reasons = vec![why];
    reasons.extend(named.map(|(_, refusal)| refusal));
    reasons.join("; ")
}

pub fn pick_of(picks: &[Pick], tool: Option<&str>) -> Result<Pick, String> {
    if let Some(tool) = tool.filter(|t| !TOOLS.contains(t)) {
        return Err(format!("{tool} is not codex, agy or claude"));
    }
    picks
        .iter()
        .find(|(t, _, _)| TOOLS.contains(&t.as_str()) && tool.is_none_or(|want| want == t))
        .cloned()
        .ok_or_else(|| match tool {
            Some(tool) => format!("the Delegation pool has no {tool} pick for {ROLE}"),
            None => format!("the Delegation pool has no pick for {ROLE}"),
        })
}

pub const BASE: &str = "origin/HEAD";
pub const GIT_SECS: u64 = 120;
pub const BUILD_SECS: u64 = 3_600;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AddError {
    pub why: String,
    pub no_base: bool,
    pub left: bool,
}

impl From<String> for AddError {
    fn from(why: String) -> AddError {
        AddError {
            why,
            ..AddError::default()
        }
    }
}

impl From<AddError> for String {
    fn from(error: AddError) -> String {
        error.why
    }
}

pub trait Worktrees: Send + Sync {
    fn add(&self, project: &Path, branch: &str, folder: &Path, base: &str) -> Result<(), AddError>;
    fn head(&self, folder: &Path) -> Option<String>;
    fn in_place(&self, _project: &Path, _folder: &Path) -> Result<bool, String> {
        Ok(true)
    }
    fn head_in_place(&self, project: &Path, folder: &Path) -> Option<String> {
        match self.in_place(project, folder) {
            Ok(true) => self.head(folder),
            _ => None,
        }
    }
    fn clean(&self, _folder: &Path) -> bool {
        false
    }
    fn changed(&self, folder: &Path) -> Result<bool, String> {
        Ok(!self.clean(folder))
    }
    fn commit(&self, _work: &Work<'_>) -> Result<(), NotCommitted> {
        Ok(())
    }
    fn tree(&self, _repo: &Path, _rev: &str) -> Option<Box<dyn Files>> {
        None
    }
    fn remove(&self, _project: &Path, _branch: &str, _folder: &Path) -> Result<(), String> {
        Ok(())
    }
    fn discard(&self, project: &Path, branch: &str, folder: &Path) -> Result<(), String> {
        self.remove(project, branch, folder)
    }
    fn undo_add(&self, project: &Path, branch: &str, folder: &Path) -> Result<(), String> {
        self.discard(project, branch, folder)
    }
    fn branch_exists(&self, _project: &Path, _branch: &str) -> bool {
        false
    }
    fn branch_gone(&self, project: &Path, branch: &str) -> bool {
        !self.branch_exists(project, branch)
    }
    fn holds_work(&self, _project: &Path, _branch: &str, _folder: &Path) -> bool {
        true
    }
    fn carries(
        &self,
        _project: &Path,
        _branch: &str,
        _commit: &str,
        _began_at: Option<&str>,
    ) -> Result<bool, String> {
        Ok(false)
    }
}

pub struct GitTree {
    repo: PathBuf,
    rev: String,
    blobs: RefCell<Option<Blobs>>,
    failed: RefCell<Option<String>>,
}

impl Files for GitTree {
    fn list(&self) -> Listing {
        let out = self.ask(GitTree::rows).unwrap_or_default();
        Listing {
            paths: out
                .split(|b| *b == 0)
                .filter_map(|row| std::str::from_utf8(row).ok()?.split_once('\t'))
                .filter(|(kind, path)| kind.starts_with(FILE_MODE) && kept_path(path))
                .map(|(_, path)| path.to_string())
                .collect(),
            cut: false,
        }
    }

    fn read(&self, path: &str, max: usize) -> Option<String> {
        let mut bytes = self.blob(path)?.bytes;
        bytes.truncate(max);
        Some(String::from_utf8_lossy(&bytes).into_owned())
    }

    fn lines(&self, path: &str) -> Option<usize> {
        self.blob(path)?.lines
    }

    fn failed(&self) -> Option<String> {
        self.failed.borrow().clone()
    }

    fn tracked(&self) -> bool {
        true
    }
}

impl GitTree {
    fn ask<T>(&self, git: impl FnOnce(&GitTree) -> Result<T, String>) -> Option<T> {
        if self.failed.borrow().is_some() {
            return None;
        }
        match git(self) {
            Ok(got) => Some(got),
            Err(why) => {
                self.failed.replace(Some(why));
                None
            }
        }
    }

    fn rows(&self) -> Result<Vec<u8>, String> {
        if no_rev(&self.repo, &self.rev)? {
            return Ok(Vec::new());
        }
        let args: [&std::ffi::OsStr; 4] = [
            "ls-tree".as_ref(),
            "-r".as_ref(),
            "-z".as_ref(),
            self.rev.as_ref(),
        ];
        git_bytes(&self.repo, &args, GIT_SECS)
    }

    fn blob(&self, path: &str) -> Option<Blob> {
        if path.contains('\n') {
            return None;
        }
        self.ask(|tree| tree.read_blob(path)).flatten()
    }

    fn read_blob(&self, path: &str) -> Result<Option<Blob>, String> {
        let mut held = self.blobs.borrow_mut();
        let mut blobs = held
            .take()
            .or_else(|| Blobs::open(&self.repo))
            .ok_or_else(|| "git cat-file did not start".to_string())?;
        let blob = blobs.read(&format!("{}:{path}\n", self.rev))?;
        *held = Some(blobs);
        Ok(blob)
    }
}

#[derive(Debug, PartialEq, Eq)]
struct Blob {
    bytes: Vec<u8>,
    lines: Option<usize>,
}

struct Blobs {
    child: Child,
    ask: ChildStdin,
    got: Receiver<Option<Blob>>,
}

impl Blobs {
    fn open(repo: &Path) -> Option<Blobs> {
        let mut child = Command::new("git")
            .arg("-C")
            .arg(repo)
            .args(["cat-file", "--batch"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .ok()?;
        let (ask, out) = (child.stdin.take()?, child.stdout.take()?);
        let (tx, got) = channel();
        std::thread::spawn(move || {
            let mut out = BufReader::new(out);
            while let Ok(blob) = next_blob(&mut out) {
                if tx.send(blob).is_err() {
                    return;
                }
            }
        });
        Some(Blobs { child, ask, got })
    }

    fn read(&mut self, spec: &str) -> Result<Option<Blob>, String> {
        self.ask
            .write_all(spec.as_bytes())
            .map_err(|e| format!("git cat-file: {e}"))?;
        self.got
            .recv_timeout(std::time::Duration::from_secs(GIT_SECS))
            .map_err(|e| format!("git cat-file: {e}"))
    }
}

impl Drop for Blobs {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn next_blob(out: &mut impl BufRead) -> std::io::Result<Option<Blob>> {
    let cut = || std::io::Error::from(std::io::ErrorKind::UnexpectedEof);
    let mut head = String::new();
    out.read_line(&mut head)?;
    let mut words = head.strip_suffix('\n').ok_or_else(cut)?.rsplit(' ');
    let Some(size) = words.next().and_then(|s| s.parse::<u64>().ok()) else {
        return Ok(None);
    };
    let blob = words.next() == Some("blob");
    let mut bytes = Vec::new();
    out.by_ref()
        .take(size.min(MAX_READ as u64))
        .read_to_end(&mut bytes)?;
    let mut tally = Tally::default();
    tally.write_all(&bytes)?;
    let rest = size - bytes.len() as u64;
    let counted = std::io::copy(&mut out.by_ref().take(rest), &mut tally)?;
    let end = std::io::copy(&mut out.by_ref().take(1), &mut std::io::sink())?;
    if (counted, end) != (rest, 1) {
        return Err(cut());
    }
    let lines = tally.lines();
    Ok(blob.then_some(Blob { bytes, lines }))
}

pub struct GitWorktrees;

static ADDING: Mutex<BTreeSet<PathBuf>> = Mutex::new(BTreeSet::new());

struct Adding(PathBuf);

impl Adding {
    fn claim(folder: &Path) -> Option<Adding> {
        let folder = folder.to_path_buf();
        let mut held = ADDING.lock().unwrap_or_else(|e| e.into_inner());
        held.insert(folder.clone()).then(|| Adding(folder))
    }
}

impl Drop for Adding {
    fn drop(&mut self) {
        let mut held = ADDING.lock().unwrap_or_else(|e| e.into_inner());
        held.remove(&self.0);
    }
}

const FILE_MODE: &str = "100";

fn git_within(dir: &Path, args: &[&std::ffi::OsStr], secs: u64) -> Result<String, String> {
    git_bytes(dir, args, secs).map(|out| String::from_utf8_lossy(&out).into_owned())
}

fn git_bytes(dir: &Path, args: &[&std::ffi::OsStr], secs: u64) -> Result<Vec<u8>, String> {
    let mut git = Command::new("git");
    git.arg("-C").arg(dir).args(args);
    run_git(git, secs, usize::MAX)
}

fn run_git(mut git: Command, secs: u64, max: usize) -> Result<Vec<u8>, String> {
    let mut child = git
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| e.to_string())?;
    let stdout = child.stdout.take();
    let (tx, got) = channel();
    std::thread::spawn(move || {
        let mut out = Vec::new();
        if let Some(mut stdout) = stdout {
            let most = (max as u64).saturating_add(1);
            let _ = stdout.by_ref().take(most).read_to_end(&mut out);
            let _ = std::io::copy(&mut stdout, &mut std::io::sink());
        }
        let _ = tx.send(out);
    });
    let until = std::time::Instant::now() + std::time::Duration::from_secs(secs);
    loop {
        match child.try_wait().map_err(|e| e.to_string())? {
            Some(status) => {
                if !status.success() {
                    return Err(format!("git exited with {status}"));
                }
                return got
                    .recv_timeout(until.saturating_duration_since(std::time::Instant::now()))
                    .map_err(|_| "git's output was not read".to_string());
            }
            None if std::time::Instant::now() >= until => {
                let _ = child.kill();
                let _ = child.try_wait();
                return Err(format!("git took longer than {secs} s"));
            }
            None => std::thread::sleep(std::time::Duration::from_millis(20)),
        }
    }
}

pub(crate) fn git_words(dir: &Path, args: &[&str]) -> Result<String, String> {
    let args: Vec<&std::ffi::OsStr> = args.iter().map(|a| a.as_ref()).collect();
    git_within(dir, &args, GIT_SECS)
}

fn no_rev(dir: &Path, rev: &str) -> Result<bool, String> {
    git_words(dir, &["rev-parse", "--revs-only", rev]).map(|out| out.trim().is_empty())
}

fn worktree_list(project: &Path) -> Result<String, String> {
    git_words(project, &["worktree", "list", "--porcelain"])
}

fn real_path(path: &Path) -> PathBuf {
    path.parent()
        .zip(path.file_name())
        .and_then(|(dir, name)| Some(dir.canonicalize().ok()?.join(name)))
        .unwrap_or_else(|| path.to_path_buf())
}

fn drop_folder(project: &Path, folder: &Path, force: &[&str]) -> Result<(), String> {
    let mut args: Vec<&std::ffi::OsStr> = vec!["worktree".as_ref(), "remove".as_ref()];
    args.extend(force.iter().map(std::ffi::OsStr::new));
    args.push(folder.as_os_str());
    let Err(error) = git_within(project, &args, GIT_SECS) else {
        return Ok(());
    };
    let at = real_path(folder);
    let listed = worktree_list(project)?
        .lines()
        .filter_map(|line| line.strip_prefix("worktree "))
        .any(|line| real_path(Path::new(line)) == at);
    if folder.exists() || listed {
        return Err(error);
    }
    Ok(())
}

fn delete_branch(project: &Path, branch: &str, judged: &str) -> Result<(), String> {
    let full = format!("refs/heads/{branch}");
    if worktree_list(project)?
        .lines()
        .any(|line| line.strip_prefix("branch ") == Some(full.as_str()))
    {
        return Err(format!("{branch} is checked out"));
    }
    git_words(project, &["update-ref", "-d", &full, judged])?;
    let section = format!("branch.{branch}");
    let _ = git_words(project, &["config", "--remove-section", &section]);
    Ok(())
}

impl Worktrees for GitWorktrees {
    fn add(&self, project: &Path, branch: &str, folder: &Path, base: &str) -> Result<(), AddError> {
        let failed = |e| format!("git worktree add {branch} from {base} failed: {e}");
        let Some(_adding) = Adding::claim(folder) else {
            return Err(failed("another start is adding it".to_string()).into());
        };
        let own = format!("refs/heads/{branch}");
        let ours = !folder.exists() && no_rev(project, &own).map_err(failed)?;
        let args: [&std::ffi::OsStr; 7] = [
            "worktree".as_ref(),
            "add".as_ref(),
            "-q".as_ref(),
            "-b".as_ref(),
            branch.as_ref(),
            folder.as_os_str(),
            base.as_ref(),
        ];
        let Err(error) = git_within(project, &args, GIT_SECS) else {
            return Ok(());
        };
        Err(AddError {
            why: failed(error),
            no_base: no_rev(project, base) == Ok(true),
            left: ours && self.undo_add(project, branch, folder).is_err(),
        })
    }

    fn head(&self, folder: &Path) -> Option<String> {
        let args: [&std::ffi::OsStr; 2] = ["rev-parse".as_ref(), "HEAD".as_ref()];
        let sha = git_within(folder, &args, GIT_SECS).ok()?.trim().to_string();
        (matches!(sha.len(), 40 | 64) && sha.chars().all(|c| c.is_ascii_hexdigit())).then_some(sha)
    }

    fn in_place(&self, project: &Path, folder: &Path) -> Result<bool, String> {
        commit::in_place(project, folder, &[])
    }

    fn clean(&self, folder: &Path) -> bool {
        self.changed(folder) == Ok(false)
    }

    fn changed(&self, folder: &Path) -> Result<bool, String> {
        commit::changed(folder, &[])
    }

    fn commit(&self, work: &Work<'_>) -> Result<(), NotCommitted> {
        commit::commit(work, &[])
    }

    fn tree(&self, repo: &Path, rev: &str) -> Option<Box<dyn Files>> {
        Some(Box::new(GitTree {
            repo: repo.to_path_buf(),
            rev: rev.to_string(),
            blobs: RefCell::default(),
            failed: RefCell::default(),
        }))
    }

    fn remove(&self, project: &Path, branch: &str, folder: &Path) -> Result<(), String> {
        let full = format!("refs/heads/{branch}");
        let tip = git_words(project, &["rev-parse", "--verify", "--quiet", &full]).ok();
        if self.holds_work(project, branch, folder) {
            return Err(format!("{} holds work, kept", folder.display()));
        }
        drop_folder(project, folder, &[])?;
        match tip {
            Some(judged) => delete_branch(project, branch, judged.trim()),
            None => Ok(()),
        }
    }

    fn discard(&self, project: &Path, branch: &str, folder: &Path) -> Result<(), String> {
        drop_folder(project, folder, &["--force"])?;
        git_words(project, &["branch", "-D", branch]).map(|_| ())
    }

    fn undo_add(&self, project: &Path, branch: &str, folder: &Path) -> Result<(), String> {
        if folder.exists() {
            std::fs::remove_dir_all(folder).map_err(|e| e.to_string())?;
        }
        drop_folder(project, folder, &["--force", "--force"])?;
        self.remove(project, branch, folder)
    }

    fn branch_exists(&self, project: &Path, branch: &str) -> bool {
        let full = format!("refs/heads/{branch}");
        let args: [&std::ffi::OsStr; 4] = [
            "show-ref".as_ref(),
            "--verify".as_ref(),
            "--quiet".as_ref(),
            full.as_ref(),
        ];
        git_within(project, &args, GIT_SECS).is_ok()
    }

    fn branch_gone(&self, project: &Path, branch: &str) -> bool {
        no_rev(project, &format!("refs/heads/{branch}")) == Ok(true)
    }

    fn holds_work(&self, project: &Path, branch: &str, folder: &Path) -> bool {
        let there = folder.exists();
        let placed = there && self.in_place(project, folder) == Ok(true);
        if there && !(placed && commit::untouched(folder, &[])) {
            return true;
        }
        let (own, others) = (
            format!("refs/heads/{branch}"),
            format!("--exclude={branch}"),
        );
        if !there && no_rev(project, &own) == Ok(true) {
            return false;
        }
        let mut args = vec!["rev-list", "--count", own.as_str()];
        if there {
            args.push("HEAD");
        }
        args.extend([
            "--not",
            others.as_str(),
            "--branches",
            "--remotes",
            "--tags",
        ]);
        let args: Vec<&std::ffi::OsStr> = args.into_iter().map(|a| a.as_ref()).collect();
        let at = if there { folder } else { project };
        !git_within(at, &args, GIT_SECS).is_ok_and(|count| count.trim() == "0")
    }

    fn carries(
        &self,
        project: &Path,
        branch: &str,
        commit: &str,
        began_at: Option<&str>,
    ) -> Result<bool, String> {
        let own = format!("refs/heads/{branch}");
        let inside = |commit: &str, rev: &str| {
            if no_rev(project, &format!("{commit}^{{commit}}"))? {
                return Ok(false);
            }
            let args = ["rev-list", "--count", "--max-count=1", commit, "--not", rev];
            git_words(project, &args).map(|count| count.trim() == "0")
        };
        if no_rev(project, &own)? || !inside(commit, &own)? || inside(commit, BASE)? {
            return Ok(false);
        }
        began_at.map_or(Ok(true), |start| inside(start, BASE))
    }
}

pub fn no_clone(project: &str) -> String {
    format!(
        "no local clone of {project} on this Mac: scan its folder with notchling checks scan first"
    )
}

pub fn local_clone(root: &Path) -> Option<PathBuf> {
    if !root.is_absolute() {
        return None;
    }
    notchling_work::checks::repo::main_root(root)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unstarted {
    NoTool,
    NoWorktree,
    Busy(usize),
    Other,
}

pub struct Launcher {
    pub(crate) runner: OnceLock<Arc<dyn DelegateRunner>>,
    pub(crate) worktrees: OnceLock<Arc<dyn Worktrees>>,
    pub(crate) picker: OnceLock<Arc<dyn Picker>>,
    pub(crate) jobs: Mutex<Vec<JoinHandle<()>>>,
    data_dir: Option<PathBuf>,
    ledger: Option<Arc<Ledger>>,
}

pub fn folder_for(data_dir: &Path, branch: &str) -> PathBuf {
    data_dir.join(WORKTREES).join(branch.replace('/', "-"))
}

pub fn delegate_args(pick: &Pick, folder: &Path, brief: &Path, fingerprint: &str) -> Vec<String> {
    delegate_args_for(pick, folder, brief, reason_for(fingerprint))
}

fn reason_for(fingerprint: &str) -> String {
    format!("make {fingerprint} a check")
}

pub fn delegate_args_for(pick: &Pick, folder: &Path, brief: &Path, reason: String) -> Vec<String> {
    let (tool, model, effort) = pick;
    let mut args = vec![tool.to_string(), "--model".to_string(), model.to_string()];
    if !effort.is_empty() {
        args.extend(["--effort".to_string(), effort.to_string()]);
    }
    if tool == "claude" {
        args.extend(["--account".to_string(), "auto".to_string()]);
    }
    args.extend([
        "--write".to_string(),
        "--folder".to_string(),
        folder.display().to_string(),
        "--reason".to_string(),
        reason,
        "--prompt-file".to_string(),
        brief.display().to_string(),
        "--timeout".to_string(),
        BUILD_SECS.to_string(),
    ]);
    args
}

impl Launcher {
    pub fn new(data_dir: Option<&Path>, ledger: Option<Arc<Ledger>>) -> Launcher {
        Launcher {
            runner: OnceLock::new(),
            worktrees: OnceLock::new(),
            picker: OnceLock::new(),
            jobs: Mutex::new(Vec::new()),
            data_dir: data_dir.map(Path::to_path_buf),
            ledger,
        }
    }

    fn pool(&self) -> Result<&Arc<dyn Picker>, String> {
        self.picker
            .get()
            .ok_or_else(|| "no Delegation pool on this daemon".to_string())
    }

    pub fn pick(&self, tool: Option<&str>) -> Result<Pick, String> {
        let pool = self.pool()?;
        pick_of(&pool.picks(ROLE), tool).map_err(|why| with_off(pool.as_ref(), tool, why))
    }

    pub fn pick_with_room(&self, tool: Option<&str>) -> Result<Pick, String> {
        let pool = self.pool()?;
        pool.with_room(ROLE)
            .and_then(|picks| pick_of(&picks, tool))
            .map_err(|why| with_off(pool.as_ref(), tool, why))
    }

    pub fn first_ask(&self) -> Vec<String> {
        let picker = self.picker.get();
        picker.map_or_else(Vec::new, |picker| picker.first_ask(ROLE))
    }

    pub fn ends_the_wait(&self, job: String) -> impl FnOnce(&str) + Send + 'static {
        let picker = self.picker.get().cloned();
        move |out| {
            if let Some(picker) = picker.filter(|_| !never_started(out.as_bytes())) {
                let _job = on_job(job);
                picker.started();
            }
        }
    }

    pub fn turned_off(&self) -> bool {
        self.picker.get().is_some_and(|picker| picker.turned_off())
    }

    pub fn builder_for(
        &self,
        row: &Row,
        pick: &Result<Pick, String>,
        tool: Option<&str>,
        started_ms: i64,
    ) -> Builder {
        let branch = match &row.builder {
            Some(_) => format!("{}-{}", branch_for(&row.fingerprint), started_ms / 1000),
            None => branch_for(&row.fingerprint),
        };
        let folder = self
            .data_dir
            .as_deref()
            .map(|d| folder_for(d, &branch))
            .unwrap_or_default();
        let (state, error) = match pick {
            Ok(_) => (BuildState::Running, None),
            Err(e) => (BuildState::Failed, Some(e.clone())),
        };
        Builder {
            tool: pick
                .as_ref()
                .map(|p| p.0.clone())
                .unwrap_or_else(|_| tool.unwrap_or_default().to_string()),
            branch,
            folder: folder.display().to_string(),
            started_ms,
            state,
            model: pick.as_ref().ok().map(|p| p.1.clone()),
            code: None,
            error,
            head: None,
            pull: None,
        }
    }

    pub fn start(
        &self,
        row: &Row,
        root: &Path,
        brief: &Path,
        pick: &Pick,
    ) -> Result<(), (Unstarted, String)> {
        let Some(builder) = row
            .builder
            .as_ref()
            .filter(|b| b.state == BuildState::Running)
        else {
            return Ok(());
        };
        let (branch, folder) = (builder.branch.clone(), PathBuf::from(&builder.folder));
        self.launch(row, root, brief, pick, &branch, &folder)
    }

    fn launch(
        &self,
        row: &Row,
        root: &Path,
        brief: &Path,
        pick: &Pick,
        branch: &str,
        folder: &Path,
    ) -> Result<(), (Unstarted, String)> {
        let other = |why: &str| (Unstarted::Other, why.to_string());
        let worktree = |why: String| (Unstarted::NoWorktree, why);
        let runner = self
            .runner
            .get()
            .cloned()
            .ok_or_else(|| other("no delegate on this daemon"))?;
        let worktrees = self
            .worktrees
            .get()
            .cloned()
            .ok_or_else(|| other("no worktrees on this daemon"))?;
        let ledger = self
            .ledger
            .clone()
            .ok_or_else(|| other("checks has no data folder"))?;
        let running = {
            let mut jobs = self.jobs.lock().unwrap_or_else(|e| e.into_inner());
            jobs.retain(|j| !j.is_finished());
            jobs.len()
        };
        if running >= MAX_JOBS {
            return Err((
                Unstarted::Busy(MAX_JOBS),
                "too many builders running".to_string(),
            ));
        }
        let root = local_clone(root).ok_or_else(|| worktree(no_clone(&row.project)))?;
        if let Some(parent) = folder.parent() {
            std::fs::create_dir_all(parent).map_err(|e| worktree(e.to_string()))?;
        }
        worktrees
            .add(&root, branch, folder, BASE)
            .map_err(|e| worktree(e.into()))?;
        let base = worktrees.head(folder);
        let mut args = delegate_args(pick, folder, brief, &row.fingerprint);
        args.push("--json".to_string());
        let job = build_of(&row.project, &row.fingerprint);
        let on_it = on_job(job.clone());
        args.extend(self.first_ask());
        drop(on_it);
        let began = self.ends_the_wait(job);
        let (project, fingerprint) = (row.project.clone(), row.fingerprint.clone());
        let (folder, mine) = (folder.to_path_buf(), branch.to_string());
        let handle = std::thread::spawn(move || {
            let (mut code, out, mut err) = runner.run(&args);
            began(&out);
            if code == 0 && runner.stopped() {
                (code, err) = (-1, t::settings::checks_upgrades_stopped().to_string());
            }
            let work = Work {
                project: &root,
                folder: &folder,
                branch: &mine,
                base: base.as_deref(),
                message: &reason_for(&fingerprint),
            };
            let saved = match code {
                0 => worktrees.commit(&work),
                _ => Ok(()),
            };
            let head = worktrees.head_in_place(&root, &folder);
            let _ = ledger.update(&project, &fingerprint, |row| {
                let Some(builder) = row.builder.as_mut().filter(|b| b.branch == mine) else {
                    return Ok(());
                };
                builder.code = Some(code);
                builder.head = head;
                if let Err(not) = saved {
                    builder.state = BuildState::Failed;
                    builder.error = Some(not.why());
                } else if code == 0 {
                    builder.state = BuildState::Done;
                } else {
                    builder.state = BuildState::Failed;
                    let said = from_json(&out).and_then(|outcome| outcome.error);
                    let said = crate::search_redact::mask(said.as_deref().unwrap_or(&err));
                    builder.error = said.lines().last().map(|l| l.chars().take(300).collect());
                }
                Ok(())
            });
        });
        self.jobs
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push(handle);
        Ok(())
    }

    pub fn ready(&self) -> bool {
        self.runner.get().is_some()
    }

    pub fn wait(&self, within: std::time::Duration) -> bool {
        let until = std::time::Instant::now() + within;
        loop {
            let done = self
                .jobs
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .iter()
                .all(JoinHandle::is_finished);
            if done {
                return true;
            }
            if std::time::Instant::now() >= until {
                return false;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
    }
}

#[cfg(test)]
#[path = "mistakes_build_tests.rs"]
mod checks_mistakes_build_tests;
