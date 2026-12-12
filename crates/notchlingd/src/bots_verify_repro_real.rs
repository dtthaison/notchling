use crate::bots_recipe::CancelToken;
use crate::bots_verify::{ReproError, ReproRequest};
use crate::bots_verify_repro::{ReproRun, ReproTrees, ReproWriter, TestRun};
use notchling_engine::catalog::roles::Roles;
use notchling_engine::checks::config::{ResolvedSet, Step};
use notchling_engine::checks::runner::{run_step_until, sandbox_available, RunPlan, Verdict};
use notchling_engine::delegate::command::{self, Context};
use notchling_engine::delegate::real::{self, Folders};
use notchling_engine::delegate::role_models;
use notchling_engine::machines::runner::{Call, Runner};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::sync::Once;
use std::time::Duration;

pub const ROLE: &str = "code";
const GIT_TIMEOUT: Duration = Duration::from_secs(120);
const WATCH_EVERY: Duration = Duration::from_secs(1);
const PROMPT_FILE: &str = "repro-prompt.txt";

fn git(dir: &Path, args: &[&str]) -> Vec<String> {
    let mut argv = vec![
        "/usr/bin/git".to_string(),
        "-C".to_string(),
        dir.to_string_lossy().into_owned(),
    ];
    argv.extend(args.iter().map(|a| a.to_string()));
    argv
}

fn call(argv: Vec<String>) -> Call {
    let mut call = Call::new(argv, GIT_TIMEOUT);
    call.env = vec![
        ("GIT_TERMINAL_PROMPT".into(), "0".into()),
        ("GIT_OPTIONAL_LOCKS".into(), "0".into()),
    ];
    call
}

pub const DEFAULT_BASE: &str = "origin/main";

pub struct GitTrees {
    runner: Arc<dyn Runner>,
    work_root: PathBuf,
    swept: Once,
}

pub fn fence_for(home: &Path, data_dir: &Path) -> Vec<PathBuf> {
    let mut deny: Vec<PathBuf> = [".claude", ".codex", ".gemini", ".ssh", "Library"]
        .iter()
        .map(|name| home.join(name))
        .collect();
    deny.push(data_dir.to_path_buf());
    deny
}

impl GitTrees {
    pub fn new(runner: Arc<dyn Runner>, work_root: PathBuf) -> GitTrees {
        GitTrees {
            runner,
            work_root,
            swept: Once::new(),
        }
    }

    pub fn sweep(&self) {
        let Ok(entries) = std::fs::read_dir(&self.work_root) else {
            return;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                let _ = std::fs::remove_dir_all(&path);
            }
        }
    }

    fn base(&self, root: &Path) -> String {
        let named = self.runner.run(&call(git(
            root,
            &["symbolic-ref", "--short", "refs/remotes/origin/HEAD"],
        )));
        let name = named.out.trim();
        if named.code == 0 && name.starts_with("origin/") && !name.contains("..") {
            name.to_string()
        } else {
            DEFAULT_BASE.to_string()
        }
    }

    pub fn dir_for(&self, request: &ReproRequest) -> PathBuf {
        let safe: String = request
            .project
            .chars()
            .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
            .take(40)
            .collect();
        self.work_root
            .join(format!("{safe}-{}-{}", request.number, std::process::id()))
    }
}

impl ReproTrees for GitTrees {
    fn make(&self, request: &ReproRequest) -> Result<PathBuf, ReproError> {
        let root = Path::new(&request.root);
        self.swept.call_once(|| self.sweep());
        std::fs::create_dir_all(&self.work_root).map_err(|_| ReproError::Unavailable)?;
        self.runner.run(&call(git(root, &["worktree", "prune"])));
        let dir = self.dir_for(request);
        self.remove(request, &dir);
        let path = dir.to_string_lossy().into_owned();
        let base = self.base(root);
        let made = self.runner.run(&call(git(
            root,
            &["worktree", "add", "--detach", &path, &base],
        )));
        if made.code != 0 {
            return Err(ReproError::Unavailable);
        }
        Ok(dir)
    }

    fn remove(&self, request: &ReproRequest, dir: &Path) {
        let path = dir.to_string_lossy().into_owned();
        self.runner.run(&call(git(
            Path::new(&request.root),
            &["worktree", "remove", "--force", &path],
        )));
        if dir.starts_with(&self.work_root) {
            let _ = std::fs::remove_dir_all(dir);
        }
    }
}

pub fn numstat(text: &str) -> Vec<(String, usize)> {
    text.lines()
        .filter_map(|line| {
            let mut parts = line.splitn(3, '\t');
            let added = parts.next()?;
            let removed = parts.next()?;
            let path = parts.next()?.trim();
            let count = |n: &str| n.parse::<usize>().unwrap_or(usize::MAX / 4);
            (!path.is_empty()).then(|| (path.to_string(), count(added) + count(removed)))
        })
        .collect()
}

pub fn classify(verdict: Verdict, output: &str) -> TestRun {
    match verdict {
        Verdict::Pass => TestRun::Passed,
        Verdict::Timeout => TestRun::TimedOut,
        Verdict::Fail if broken(output) => TestRun::Broken,
        Verdict::Fail => TestRun::Failed {
            tail: output.to_string(),
        },
        Verdict::Error | Verdict::Skipped => TestRun::Broken,
    }
}

fn broken(output: &str) -> bool {
    output.contains("could not compile")
        || output.contains("error[E")
        || output.contains("running 0 tests")
        || output.contains("no test target matches")
}

pub fn test_argv(dir: &Path, test: &str) -> Option<Vec<String>> {
    dir.join("Cargo.toml").is_file().then(|| {
        ["cargo", "test", "--offline", test]
            .iter()
            .map(|s| s.to_string())
            .collect()
    })
}

pub struct GitRun {
    runner: Arc<dyn Runner>,
    scratch: PathBuf,
    deny: Vec<PathBuf>,
    sandbox: bool,
}

impl GitRun {
    pub fn new(runner: Arc<dyn Runner>, scratch: PathBuf, deny: Vec<PathBuf>) -> GitRun {
        GitRun {
            runner,
            scratch,
            deny,
            sandbox: sandbox_available(),
        }
    }

    pub fn sandboxed(mut self, sandbox: bool) -> GitRun {
        self.sandbox = sandbox;
        self
    }

    pub fn plan(&self, dir: &Path, temp: PathBuf, home: PathBuf) -> RunPlan {
        RunPlan {
            project: dir.to_path_buf(),
            temp,
            home: Some(home),
            sandbox: self.sandbox,
            deny: self.deny.clone(),
        }
    }
}

impl ReproRun for GitRun {
    fn changed(&self, dir: &Path) -> Vec<(String, usize)> {
        self.runner
            .run(&call(git(dir, &["add", "--intent-to-add", "--all"])));
        let diff = self
            .runner
            .run(&call(git(dir, &["diff", "--numstat", "HEAD"])));
        if diff.code != 0 {
            return vec![("?".to_string(), usize::MAX / 4)];
        }
        numstat(&diff.out)
    }

    fn run(&self, dir: &Path, test: &str, deadline: Duration, cancel: &CancelToken) -> TestRun {
        if !self.sandbox {
            return TestRun::NoSandbox;
        }
        let Some(argv) = test_argv(dir, test) else {
            return TestRun::Broken;
        };
        let home = self.scratch.join("home");
        let temp = self.scratch.join("tmp");
        if std::fs::create_dir_all(&home).is_err() || std::fs::create_dir_all(&temp).is_err() {
            return TestRun::Broken;
        }
        let set = ResolvedSet {
            name: "repro".into(),
            budget_seconds: deadline.as_secs(),
            steps: vec![Step {
                id: test.to_string(),
                run: argv,
                layer: None,
                timeout_seconds: Some(deadline.as_secs()),
            }],
            env_pass: vec!["PATH".into(), "CARGO_HOME".into(), "RUSTUP_HOME".into()],
            network: false,
            writes: vec![],
            scripts: BTreeMap::new(),
        };
        let plan = self.plan(dir, temp, home);
        let step = run_step_until(
            &set,
            0,
            &plan,
            &[],
            deadline,
            &|name| std::env::var(name).ok(),
            &|| cancel.is_cancelled(),
        );
        classify(step.verdict, &step.output)
    }
}

pub struct DelegateWriter {
    folders: Folders,
}

impl DelegateWriter {
    pub fn new(folders: Folders) -> DelegateWriter {
        DelegateWriter { folders }
    }
}

pub fn writer_args(
    pick: &(String, String, String),
    dir: &Path,
    prompt: &Path,
    budget: Duration,
) -> Vec<String> {
    let (tool, model, effort) = pick;
    let mut args = vec![tool.clone(), "--model".into(), model.clone()];
    if !effort.is_empty() {
        args.extend(["--effort".into(), effort.clone()]);
    }
    args.extend([
        "--write".into(),
        "--folder".into(),
        dir.to_string_lossy().into_owned(),
        "--timeout".into(),
        budget.as_secs().max(1).to_string(),
        "--json".into(),
        "--prompt-file".into(),
        prompt.to_string_lossy().into_owned(),
    ]);
    args
}

pub fn prompt_path(dir: &Path) -> PathBuf {
    dir.join(PROMPT_FILE)
}

impl ReproWriter for DelegateWriter {
    fn write(
        &self,
        dir: &Path,
        brief: &str,
        budget: Duration,
        cancel: &CancelToken,
    ) -> Result<(), ReproError> {
        let stop = Arc::new(AtomicBool::new(false));
        let deps = real::deps(&self.folders, stop.clone());
        let roles = Roles::load(deps.catalog_file.as_deref());
        let pick = role_models::find(ROLE, &roles, &deps)
            .picks
            .into_iter()
            .next()
            .ok_or(ReproError::Unavailable)?;
        let prompt = prompt_path(dir);
        std::fs::write(&prompt, brief).map_err(|_| ReproError::Failed)?;
        let args = writer_args(&pick, dir, &prompt, budget);
        let ctx = Context {
            cwd: dir,
            home: Some(&self.folders.home),
            depth: None,
            record: None,
        };
        let done = AtomicBool::new(false);
        let over = AtomicBool::new(false);
        let started = std::time::Instant::now();
        let (mut out, mut err) = (Vec::new(), Vec::new());
        let code = std::thread::scope(|scope| {
            scope.spawn(|| {
                while !done.load(Ordering::SeqCst) {
                    if cancel.wait(WATCH_EVERY) {
                        stop.store(true, Ordering::SeqCst);
                        break;
                    }
                    if started.elapsed() >= budget {
                        over.store(true, Ordering::SeqCst);
                        stop.store(true, Ordering::SeqCst);
                        break;
                    }
                }
            });
            let code = command::run(&args, &ctx, deps, &mut out, &mut err);
            done.store(true, Ordering::SeqCst);
            code
        });
        let _ = std::fs::remove_file(&prompt);
        if cancel.is_cancelled() {
            return Err(ReproError::Cancelled);
        }
        if code != 0 || over.load(Ordering::SeqCst) {
            return Err(ReproError::Failed);
        }
        Ok(())
    }
}

#[cfg(test)]
#[path = "bots_verify_repro_real_tests.rs"]
mod tests;
