use crate::checks_ops::Clock;
use crate::cluster_dispatch_delegate::DelegateRunner;
use notchling_engine::checks::ledger::{branch_for, BuildState, Builder, Ledger, Row};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex, OnceLock};
use std::thread::JoinHandle;

pub const WORKTREES: &str = "checks/worktrees";
pub const DEFAULT_TOOL: &str = "codex";
pub const TOOLS: [&str; 3] = ["codex", "agy", "claude"];
const MAX_JOBS: usize = 16;

pub trait Worktrees: Send + Sync {
    fn add(&self, project: &Path, branch: &str, folder: &Path) -> Result<(), String>;
}

pub struct GitWorktrees;

impl Worktrees for GitWorktrees {
    fn add(&self, project: &Path, branch: &str, folder: &Path) -> Result<(), String> {
        let status = Command::new("git")
            .arg("-C")
            .arg(project)
            .args(["worktree", "add", "-q", "-b", branch])
            .arg(folder)
            .arg("HEAD")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .map_err(|e| e.to_string())?;
        if status.success() {
            Ok(())
        } else {
            Err(format!("git worktree add {branch} failed"))
        }
    }
}

pub struct Launcher {
    pub(crate) runner: OnceLock<Arc<dyn DelegateRunner>>,
    pub(crate) worktrees: OnceLock<Arc<dyn Worktrees>>,
    pub(crate) jobs: Mutex<Vec<JoinHandle<()>>>,
    data_dir: Option<PathBuf>,
    ledger: Option<Arc<Ledger>>,
}

pub fn folder_for(data_dir: &Path, branch: &str) -> PathBuf {
    data_dir.join(WORKTREES).join(branch.replace('/', "-"))
}

pub fn delegate_args(tool: &str, folder: &Path, brief: &Path, fingerprint: &str) -> Vec<String> {
    vec![
        tool.to_string(),
        "--write".to_string(),
        "--folder".to_string(),
        folder.display().to_string(),
        "--reason".to_string(),
        format!("make {fingerprint} a check"),
        "--prompt-file".to_string(),
        brief.display().to_string(),
    ]
}

impl Launcher {
    pub fn new(data_dir: Option<&Path>, ledger: Option<Arc<Ledger>>) -> Launcher {
        Launcher {
            runner: OnceLock::new(),
            worktrees: OnceLock::new(),
            jobs: Mutex::new(Vec::new()),
            data_dir: data_dir.map(Path::to_path_buf),
            ledger,
        }
    }

    pub fn start(
        &self,
        row: &Row,
        root: &Path,
        brief: &Path,
        tool: &str,
        clock: &Clock,
    ) -> Builder {
        let branch = branch_for(&row.fingerprint);
        let folder = self
            .data_dir
            .as_deref()
            .map(|d| folder_for(d, &branch))
            .unwrap_or_default();
        let mut builder = Builder {
            tool: tool.to_string(),
            branch: branch.clone(),
            folder: folder.display().to_string(),
            started_ms: clock(),
            state: BuildState::Running,
            code: None,
            error: None,
        };
        let save = |builder: &Builder| {
            if let Some(ledger) = &self.ledger {
                let _ = ledger.set_builder(&row.project, &row.fingerprint, builder.clone());
            }
        };
        save(&builder);
        if let Err(error) = self.launch(row, root, brief, tool, &branch, &folder) {
            builder.state = BuildState::Failed;
            builder.error = Some(error);
            save(&builder);
        }
        builder
    }

    fn launch(
        &self,
        row: &Row,
        root: &Path,
        brief: &Path,
        tool: &str,
        branch: &str,
        folder: &Path,
    ) -> Result<(), String> {
        if !TOOLS.contains(&tool) {
            return Err(format!("{tool} is not codex, agy or claude"));
        }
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
        let mut jobs = self.jobs.lock().unwrap_or_else(|e| e.into_inner());
        jobs.retain(|j| !j.is_finished());
        if jobs.len() >= MAX_JOBS {
            return Err("too many builders running".to_string());
        }
        if let Some(parent) = folder.parent() {
            std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        worktrees.add(root, branch, folder)?;
        let args = delegate_args(tool, folder, brief, &row.fingerprint);
        let (project, fingerprint) = (row.project.clone(), row.fingerprint.clone());
        let handle = std::thread::spawn(move || {
            let (code, _, err) = runner.run(&args);
            let _ = ledger.update(&project, &fingerprint, |row| {
                if let Some(builder) = row.builder.as_mut() {
                    builder.code = Some(code);
                    if code == 0 {
                        builder.state = BuildState::Done;
                    } else {
                        builder.state = BuildState::Failed;
                        builder.error = err.lines().last().map(|l| l.chars().take(300).collect());
                    }
                }
                Ok(())
            });
        });
        jobs.push(handle);
        Ok(())
    }

    pub fn wait(&self) {
        let jobs: Vec<JoinHandle<()>> =
            std::mem::take(&mut *self.jobs.lock().unwrap_or_else(|e| e.into_inner()));
        for job in jobs {
            let _ = job.join();
        }
    }
}
