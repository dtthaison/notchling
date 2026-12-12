use crate::bots_recipe::CancelToken;
use crate::bots_review_real::{confine, only_agy, reply_text};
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
use std::io::Write;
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
            let Ok(meta) = path.symlink_metadata() else {
                continue;
            };
            if meta.is_dir() {
                if !owner_of(&path).exists() {
                    let _ = std::fs::remove_dir_all(&path);
                }
                continue;
            }
            let Some(dir) = path
                .to_str()
                .and_then(|p| p.strip_suffix(OWNER_SUFFIX))
                .map(PathBuf::from)
            else {
                continue;
            };
            let owner = std::fs::read_to_string(&path)
                .ok()
                .and_then(|text| text.trim().parse::<u32>().ok());
            if owner.is_some_and(notchling_engine::delegate::record::pid_alive) {
                continue;
            }
            if dir
                .symlink_metadata()
                .is_ok_and(|m| m.is_dir() && !m.file_type().is_symlink())
            {
                let _ = std::fs::remove_dir_all(&dir);
            }
            let _ = std::fs::remove_file(&path);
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

    pub fn claim(&self, request: &ReproRequest) -> std::io::Result<PathBuf> {
        let safe: String = request
            .project
            .chars()
            .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
            .take(40)
            .collect();
        std::fs::create_dir_all(&self.work_root)?;
        let (mut file, owner) = tempfile::Builder::new()
            .prefix(&format!("{safe}-{}-", request.number))
            .suffix(OWNER_SUFFIX)
            .rand_bytes(12)
            .tempfile_in(&self.work_root)?
            .keep()
            .map_err(|e| e.error)?;
        let written = file.write_all(std::process::id().to_string().as_bytes());
        let dir = owner
            .to_str()
            .and_then(|p| p.strip_suffix(OWNER_SUFFIX))
            .map(PathBuf::from);
        match (written, dir) {
            (Ok(()), Some(dir)) if std::fs::create_dir(&dir).is_ok() => Ok(dir),
            _ => {
                let _ = std::fs::remove_file(&owner);
                Err(std::io::Error::other("claim"))
            }
        }
    }
}

const OWNER_SUFFIX: &str = ".owner";

fn owner_of(dir: &Path) -> PathBuf {
    let mut name = dir.as_os_str().to_os_string();
    name.push(OWNER_SUFFIX);
    PathBuf::from(name)
}

impl ReproTrees for GitTrees {
    fn make(&self, request: &ReproRequest) -> Result<PathBuf, ReproError> {
        let root = Path::new(&request.root);
        self.swept.call_once(|| self.sweep());
        self.runner.run(&call(git(root, &["worktree", "prune"])));
        let dir = self.claim(request).map_err(|_| ReproError::Unavailable)?;
        let path = dir.to_string_lossy().into_owned();
        let base = self.base(root);
        let made = self.runner.run(&call(git(
            root,
            &["worktree", "add", "--detach", &path, &base],
        )));
        if made.code != 0 {
            self.remove(request, &dir);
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
        if dir.parent() == Some(self.work_root.as_path()) {
            let _ = std::fs::remove_dir_all(dir);
            let _ = std::fs::remove_file(owner_of(dir));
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

fn classify(test: &str, verdict: Verdict, code: Option<i32>, output: &str) -> TestRun {
    let marker = format!("test {test} ... ");
    let mut results = output.lines().filter_map(|line| line.strip_prefix(&marker));
    let result = results.next();
    if results.next().is_some() {
        return TestRun::Broken;
    }
    match (verdict, code, result) {
        (Verdict::Timeout, _, _) => TestRun::TimedOut,
        (Verdict::Pass, Some(0), Some("ok"))
            if output.contains("test result: ok. 1 passed; 0 failed") =>
        {
            TestRun::Passed
        }
        (Verdict::Fail, Some(101), Some("FAILED"))
            if output.contains("test result: FAILED. 0 passed; 1 failed") =>
        {
            TestRun::Failed {
                tail: super::failure_evidence(test, output),
            }
        }
        _ => TestRun::Broken,
    }
}

pub fn test_argv(dir: &Path, test: &str) -> Option<Vec<String>> {
    dir.join("Cargo.toml").is_file().then(|| {
        [
            "cargo",
            "test",
            "--offline",
            "--locked",
            "--test",
            test,
            "--",
            "--exact",
            test,
        ]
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

fn private_run(root: &Path) -> std::io::Result<tempfile::TempDir> {
    std::fs::create_dir_all(root)?;
    let mut builder = tempfile::Builder::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        builder.permissions(std::fs::Permissions::from_mode(0o700));
    }
    builder.prefix("run-").tempdir_in(root)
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
        let Ok(scratch) = private_run(&self.scratch) else {
            return TestRun::Broken;
        };
        let temp = scratch.path().to_path_buf();
        let home = temp.clone();
        #[cfg(unix)]
        if let Some(user) = std::env::var_os("HOME") {
            let cargo = temp.join(".cargo");
            if std::fs::create_dir_all(&cargo).is_err() {
                return TestRun::Broken;
            }
            for cache in ["registry", "git"] {
                let source = Path::new(&user).join(".cargo").join(cache);
                if source.is_dir() && std::os::unix::fs::symlink(source, cargo.join(cache)).is_err()
                {
                    return TestRun::Broken;
                }
            }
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
            env_pass: vec![],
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
        classify(test, step.verdict, step.exit, &step.output)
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

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct TestFile {
    source: String,
}

fn install_test(dir: &Path, test: &str, reply: &str) -> Result<(), ReproError> {
    let TestFile { source } = serde_json::from_str(reply).map_err(|_| ReproError::Failed)?;
    if source.len() > 64 * 1024
        || source.lines().count() > super::MAX_LINES
        || !source.contains(&format!("fn {test}("))
        || !source.contains("#[test]")
        || source.contains('\0')
    {
        return Err(ReproError::Failed);
    }
    let tests = dir.join("tests");
    match std::fs::create_dir(&tests) {
        Ok(()) => (),
        Err(e)
            if e.kind() == std::io::ErrorKind::AlreadyExists
                && tests.symlink_metadata().is_ok_and(|m| m.is_dir()) => {}
        Err(_) => return Err(ReproError::Failed),
    }
    std::fs::File::create_new(tests.join(format!("{test}.rs")))
        .and_then(|mut f| f.write_all(source.as_bytes()))
        .map_err(|_| ReproError::Failed)
}

impl ReproWriter for DelegateWriter {
    fn write(
        &self,
        dir: &Path,
        test: &str,
        brief: &str,
        budget: Duration,
        cancel: &CancelToken,
    ) -> Result<(), ReproError> {
        let stop = Arc::new(AtomicBool::new(false));
        let mut deps = confine(real::deps(&self.folders, stop.clone()));
        deps.network = false;
        let roles = Roles::load(deps.catalog_file.as_deref());
        let pick = only_agy(&role_models::find(ROLE, &roles, &deps).picks)
            .or_else(|| {
                only_agy(&role_models::find(crate::bots_review_real::ROLE, &roles, &deps).picks)
            })
            .ok_or(ReproError::Unavailable)?;
        let private = tempfile::tempdir().map_err(|_| ReproError::Failed)?;
        let prompt = private.path().join(PROMPT_FILE);
        let empty = private.path().join("empty");
        std::fs::create_dir(&empty).map_err(|_| ReproError::Failed)?;
        std::fs::File::create_new(&prompt)
            .and_then(|mut file| file.write_all(brief.as_bytes()))
            .map_err(|_| ReproError::Failed)?;
        let args = writer_args(&pick, &empty, &prompt, budget);
        let ctx = Context {
            cwd: &empty,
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
        if cancel.is_cancelled() {
            return Err(ReproError::Cancelled);
        }
        if code != 0 || over.load(Ordering::SeqCst) {
            return Err(ReproError::Failed);
        }
        let reply = reply_text(&String::from_utf8_lossy(&out), crate::acting_ops::now_ms())
            .map_err(|_| ReproError::Failed)?;
        install_test(dir, test, &reply)
    }
}

#[cfg(test)]
#[path = "bots_verify_repro_real_tests.rs"]
mod tests;
