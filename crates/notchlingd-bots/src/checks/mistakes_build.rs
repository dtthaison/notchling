use crate::cluster_dispatch_delegate::DelegateRunner;
use notchling_work::checks::files::{Files, Listing};
use notchling_work::checks::ledger::{branch_for, BuildState, Builder, Ledger, Row};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex, OnceLock};
use std::thread::JoinHandle;

pub const WORKTREES: &str = "checks/worktrees";
pub const ROLE: &str = "code";
pub const TOOLS: [&str; 3] = ["codex", "agy", "claude"];
const MAX_JOBS: usize = 16;

pub type Pick = (String, String, String);

pub trait Picker: Send + Sync {
    fn picks(&self, role: &str) -> Vec<Pick>;
}

pub struct PoolPicker {
    make: crate::bots_review_real::MakeDeps,
}

impl PoolPicker {
    pub fn new(folders: notchling_engine::delegate::real::Folders) -> PoolPicker {
        PoolPicker {
            make: Arc::new(move |stop| notchling_engine::delegate::real::deps(&folders, stop)),
        }
    }
}

impl Picker for PoolPicker {
    fn picks(&self, role: &str) -> Vec<Pick> {
        let deps = (self.make)(Arc::new(std::sync::atomic::AtomicBool::new(false)));
        let roles = notchling_engine::catalog::roles::Roles::load(deps.catalog_file.as_deref());
        notchling_engine::delegate::role_models::find(role, &roles, &deps).picks
    }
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

pub trait Worktrees: Send + Sync {
    fn add(&self, project: &Path, branch: &str, folder: &Path, base: &str) -> Result<(), String>;
    fn head(&self, folder: &Path) -> Option<String>;
    fn clean(&self, _folder: &Path) -> bool {
        false
    }
    fn tree(&self, _repo: &Path, _rev: &str) -> Option<Box<dyn Files>> {
        None
    }
    fn remove(&self, _project: &Path, _branch: &str, _folder: &Path) -> Result<(), String> {
        Ok(())
    }
    fn branch_exists(&self, _project: &Path, _branch: &str) -> bool {
        false
    }
    fn commits_beyond(&self, _project: &Path, _branch: &str, _base: &str) -> Result<usize, String> {
        Ok(0)
    }
    fn busy(&self, _project: &Path, _branch: &str, _folder: &Path) -> bool {
        false
    }
}

pub struct GitTree {
    repo: PathBuf,
    rev: String,
}

impl Files for GitTree {
    fn list(&self) -> Listing {
        let args: [&std::ffi::OsStr; 5] = [
            "ls-tree".as_ref(),
            "-r".as_ref(),
            "-z".as_ref(),
            "--name-only".as_ref(),
            self.rev.as_ref(),
        ];
        let out = git_within(&self.repo, &args, GIT_SECS).unwrap_or_default();
        Listing {
            paths: out
                .split('\0')
                .filter(|p| !p.is_empty())
                .map(str::to_string)
                .collect(),
            cut: false,
        }
    }

    fn read(&self, path: &str, max: usize) -> Option<String> {
        let spec = format!("{}:{path}", self.rev);
        let args: [&std::ffi::OsStr; 2] = ["show".as_ref(), spec.as_ref()];
        let mut text = git_within(&self.repo, &args, GIT_SECS).ok()?;
        if text.len() > max {
            let mut cut = max;
            while !text.is_char_boundary(cut) {
                cut -= 1;
            }
            text.truncate(cut);
        }
        Some(text)
    }
}

pub struct GitWorktrees;

fn git_within(dir: &Path, args: &[&std::ffi::OsStr], secs: u64) -> Result<String, String> {
    use std::io::Read;
    let mut child = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| e.to_string())?;
    let until = std::time::Instant::now() + std::time::Duration::from_secs(secs);
    loop {
        match child.try_wait().map_err(|e| e.to_string())? {
            Some(status) => {
                let mut out = String::new();
                if let Some(mut stdout) = child.stdout.take() {
                    let _ = stdout.read_to_string(&mut out);
                }
                return if status.success() {
                    Ok(out)
                } else {
                    Err(format!("git exited with {status}"))
                };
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

impl Worktrees for GitWorktrees {
    fn add(&self, project: &Path, branch: &str, folder: &Path, base: &str) -> Result<(), String> {
        let args: [&std::ffi::OsStr; 7] = [
            "worktree".as_ref(),
            "add".as_ref(),
            "-q".as_ref(),
            "-b".as_ref(),
            branch.as_ref(),
            folder.as_os_str(),
            base.as_ref(),
        ];
        git_within(project, &args, GIT_SECS)
            .map(|_| ())
            .map_err(|e| format!("git worktree add {branch} from {base} failed: {e}"))
    }

    fn head(&self, folder: &Path) -> Option<String> {
        let args: [&std::ffi::OsStr; 2] = ["rev-parse".as_ref(), "HEAD".as_ref()];
        let sha = git_within(folder, &args, GIT_SECS).ok()?.trim().to_string();
        (sha.len() == 40 && sha.chars().all(|c| c.is_ascii_hexdigit())).then_some(sha)
    }

    fn clean(&self, folder: &Path) -> bool {
        let args: [&std::ffi::OsStr; 3] = [
            "status".as_ref(),
            "--porcelain".as_ref(),
            "--untracked-files=all".as_ref(),
        ];
        git_within(folder, &args, GIT_SECS).is_ok_and(|out| out.trim().is_empty())
    }

    fn tree(&self, repo: &Path, rev: &str) -> Option<Box<dyn Files>> {
        Some(Box::new(GitTree {
            repo: repo.to_path_buf(),
            rev: rev.to_string(),
        }))
    }

    fn remove(&self, project: &Path, branch: &str, folder: &Path) -> Result<(), String> {
        let tree = if folder.exists() {
            let gone: [&std::ffi::OsStr; 4] = [
                "worktree".as_ref(),
                "remove".as_ref(),
                "--force".as_ref(),
                folder.as_os_str(),
            ];
            git_within(project, &gone, GIT_SECS).map(|_| ())
        } else {
            Ok(())
        };
        let drop = if tree.is_ok() && self.branch_exists(project, branch) {
            let args: [&std::ffi::OsStr; 3] = ["branch".as_ref(), "-D".as_ref(), branch.as_ref()];
            git_within(project, &args, GIT_SECS).map(|_| ())
        } else {
            Ok(())
        };
        tree.and(drop)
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

    fn commits_beyond(&self, project: &Path, branch: &str, base: &str) -> Result<usize, String> {
        let range = format!("{base}..{branch}");
        let args: [&std::ffi::OsStr; 3] = ["rev-list".as_ref(), "--count".as_ref(), range.as_ref()];
        let out = git_within(project, &args, GIT_SECS)?;
        out.trim()
            .parse::<usize>()
            .map_err(|e| format!("bad commit count for {range}: {e}"))
    }

    fn busy(&self, project: &Path, branch: &str, folder: &Path) -> bool {
        let args: [&std::ffi::OsStr; 3] =
            ["worktree".as_ref(), "list".as_ref(), "--porcelain".as_ref()];
        let Ok(out) = git_within(project, &args, GIT_SECS) else {
            return false;
        };
        let target_branch = format!("branch refs/heads/{branch}");
        let mut current: Option<PathBuf> = None;
        for line in out.lines() {
            if let Some(path) = line.strip_prefix("worktree ") {
                current = Some(PathBuf::from(path));
            } else if line == target_branch {
                if current.as_deref() != Some(folder) {
                    return true;
                }
            } else if line.is_empty() {
                current = None;
            }
        }
        false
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
    delegate_args_for(pick, folder, brief, format!("make {fingerprint} a check"))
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

    pub fn pick(&self, tool: Option<&str>) -> Result<Pick, String> {
        self.picker
            .get()
            .ok_or_else(|| "no Delegation pool on this daemon".to_string())
            .and_then(|picker| pick_of(&picker.picks(ROLE), tool))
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

    pub fn fail(&self, row: &Row, error: String) {
        let (Some(ledger), Some(mine)) = (&self.ledger, row.builder.as_ref()) else {
            return;
        };
        let _ = ledger.update(&row.project, &row.fingerprint, |kept| {
            if let Some(builder) = kept.builder.as_mut().filter(|b| b.branch == mine.branch) {
                builder.state = BuildState::Failed;
                builder.error = Some(error);
            }
            Ok(())
        });
    }

    pub fn start(&self, row: &Row, root: &Path, brief: &Path, pick: &Pick) {
        let Some(builder) = row
            .builder
            .as_ref()
            .filter(|b| b.state == BuildState::Running)
        else {
            return;
        };
        let (branch, folder) = (builder.branch.clone(), PathBuf::from(&builder.folder));
        if let Err(error) = self.launch(row, root, brief, pick, &branch, &folder) {
            self.fail(row, error);
        }
    }

    fn launch(
        &self,
        row: &Row,
        root: &Path,
        brief: &Path,
        pick: &Pick,
        branch: &str,
        folder: &Path,
    ) -> Result<(), String> {
        let runner = self
            .runner
            .get()
            .cloned()
            .ok_or_else(|| "no delegate on this daemon".to_string())?;
        let worktrees = self
            .worktrees
            .get()
            .cloned()
            .ok_or_else(|| "no worktrees on this daemon".to_string())?;
        let ledger = self
            .ledger
            .clone()
            .ok_or_else(|| "checks has no data folder".to_string())?;
        let running = {
            let mut jobs = self.jobs.lock().unwrap_or_else(|e| e.into_inner());
            jobs.retain(|j| !j.is_finished());
            jobs.len()
        };
        if running >= MAX_JOBS {
            return Err("too many builders running".to_string());
        }
        let root = local_clone(root).ok_or_else(|| no_clone(&row.project))?;
        if let Some(parent) = folder.parent() {
            std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        worktrees.add(&root, branch, folder, BASE)?;
        let args = delegate_args(pick, folder, brief, &row.fingerprint);
        let (project, fingerprint) = (row.project.clone(), row.fingerprint.clone());
        let (folder, mine) = (folder.to_path_buf(), branch.to_string());
        let handle = std::thread::spawn(move || {
            let (code, _, err) = runner.run(&args);
            let head = worktrees.head(&folder);
            let _ = ledger.update(&project, &fingerprint, |row| {
                let Some(builder) = row.builder.as_mut().filter(|b| b.branch == mine) else {
                    return Ok(());
                };
                builder.code = Some(code);
                builder.head = head;
                if code == 0 {
                    builder.state = BuildState::Done;
                } else {
                    builder.state = BuildState::Failed;
                    builder.error = err.lines().last().map(|l| l.chars().take(300).collect());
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
