use crate::bots_first_asks::{FirstAsks, Said};
use crate::bots_ports::LimitsGate;
use crate::bots_recipe::CancelToken;
use crate::bots_review_ports::ReviewError;
use crate::bots_review_real::{confine, reply_text, MakeDeps, Pick, RunDir, PICK_TTL};
use crate::bots_tool_free::{self as tool_free, Kept, WRITER_ROLES};
use crate::bots_verify::{ReproError, ReproRequest};
use crate::bots_verify_repro::{ReproRun, ReproTrees, ReproWriter, TestRun};
use crate::delegate_claude_seat::{ClaudeCall, Unseated};
use notchling_engine::delegate::command::{self, Context};
use notchling_engine::delegate::deps::Deps;
use notchling_engine::delegate::real::{self, Folders};
use notchling_engine::delegate::target::keeps_tools_off;
use notchling_engine::machines::runner::{Call, Runner};
use notchling_locale as t;
use notchling_work::bots::review::fence_token;
use notchling_work::checks::bot_box::{end_boxed, make_marks};
use notchling_work::checks::config::{ResolvedSet, Step, REPRO, REPRO_FETCH};
use notchling_work::checks::pids::Pids;
use notchling_work::checks::repro_box::sandbox_refused;
use notchling_work::checks::runner::{
    run_step_until, sandbox_available, RunPlan, StepResult, Verdict,
};
use std::collections::BTreeMap;
use std::io::{Read, Seek, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::sync::{Mutex, Once};
use std::time::Duration;

const GIT_TIMEOUT: Duration = Duration::from_secs(120);
const WATCH_EVERY: Duration = Duration::from_secs(1);
const CONFIG_MAX: u64 = 1 << 20;
const COPY: &str = "vendor";

const SAFE_GIT: [&str; 14] = [
    "/usr/bin/env",
    "-i",
    "PATH=/usr/bin:/bin",
    "HOME=/var/empty",
    "GIT_CONFIG_NOSYSTEM=1",
    "GIT_CONFIG_GLOBAL=/dev/null",
    "GIT_TERMINAL_PROMPT=0",
    "GIT_OPTIONAL_LOCKS=0",
    "/usr/bin/git",
    "-c",
    "core.hooksPath=/dev/null",
    "-c",
    "core.fsmonitor=false",
    "-c",
];

const ENV_PART: usize = 8;

fn safe_git_with(overrides: &[(String, String)]) -> Vec<String> {
    let mut argv: Vec<String> = SAFE_GIT[..ENV_PART].iter().map(|a| a.to_string()).collect();
    if !overrides.is_empty() {
        argv.push(format!("GIT_CONFIG_COUNT={}", overrides.len()));
        for (index, (key, value)) in overrides.iter().enumerate() {
            argv.push(format!("GIT_CONFIG_KEY_{index}={key}"));
            argv.push(format!("GIT_CONFIG_VALUE_{index}={value}"));
        }
    }
    argv.extend(SAFE_GIT[ENV_PART..].iter().map(|a| a.to_string()));
    argv.push("core.attributesFile=/dev/null".into());
    argv
}

fn safe_git() -> Vec<String> {
    safe_git_with(&[])
}

pub(super) fn git(dir: &Path, args: &[&str]) -> Vec<String> {
    let mut argv = safe_git();
    argv.push("-C".into());
    argv.push(dir.to_string_lossy().into_owned());
    argv.extend(args.iter().map(|a| a.to_string()));
    argv
}

pub fn filter_names(listing: &str) -> Option<Vec<String>> {
    let mut names = Vec::new();
    for key in listing.split('\0').filter(|key| !key.is_empty()) {
        let Some(rest) = key
            .get(..7)
            .filter(|p| p.eq_ignore_ascii_case("filter."))
            .map(|p| &key[p.len()..])
        else {
            continue;
        };
        let Some((name, _)) = rest.rsplit_once('.') else {
            continue;
        };
        if name.contains('\n') {
            return None;
        }
        if !name.is_empty() {
            names.push(name.to_string());
        }
    }
    names.sort();
    names.dedup();
    Some(names)
}

pub(super) fn guarded(runner: &dyn Runner, dir: &Path, args: &[&str]) -> Option<Vec<String>> {
    let listed = runner.run(&call(git(
        dir,
        &["config", "--name-only", "-z", "--get-regexp", "^filter\\."],
    )));
    if listed.code != 0 && listed.code != 1 {
        return None;
    }
    let mut overrides = Vec::new();
    for name in filter_names(&listed.out)? {
        for (variable, value) in [
            ("clean", ""),
            ("smudge", ""),
            ("process", ""),
            ("required", "false"),
        ] {
            overrides.push((format!("filter.{name}.{variable}"), value.to_string()));
        }
    }
    let mut argv = safe_git_with(&overrides);
    argv.push("-C".into());
    argv.push(dir.to_string_lossy().into_owned());
    argv.extend(args.iter().map(|a| a.to_string()));
    Some(argv)
}

const GIT_FLOOR: (u32, u32) = (2, 31);

pub fn git_version(out: &str) -> Option<(u32, u32)> {
    let rest = out.trim().strip_prefix("git version ")?;
    let mut parts = rest.split(|c: char| !c.is_ascii_digit());
    let major = parts.next()?.parse().ok()?;
    let minor = parts.next()?.parse().ok()?;
    Some((major, minor))
}

pub(super) fn recent_git(runner: &dyn Runner) -> bool {
    let ran = runner.run(&call(vec!["/usr/bin/git".into(), "--version".into()]));
    ran.code == 0 && git_version(&ran.out).is_some_and(|version| version >= GIT_FLOOR)
}

#[derive(Default)]
pub(super) struct GitGate(Mutex<bool>);

impl GitGate {
    pub(super) fn allows(&self, runner: &dyn Runner) -> bool {
        let mut known = self.0.lock().unwrap_or_else(|e| e.into_inner());
        if !*known {
            *known = recent_git(runner);
        }
        *known
    }
}

pub(super) fn call(argv: Vec<String>) -> Call {
    Call::new(argv, GIT_TIMEOUT)
}

pub struct GitTrees {
    runner: Arc<dyn Runner>,
    work_root: PathBuf,
    swept: Once,
    gate: GitGate,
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
            gate: GitGate::default(),
        }
    }

    pub fn sweep(&self) {
        let Ok(entries) = std::fs::read_dir(&self.work_root) else {
            return;
        };
        let mut repos = std::collections::BTreeSet::new();
        for entry in entries.flatten() {
            let path = entry.path();
            let Ok(meta) = path.symlink_metadata() else {
                continue;
            };
            if meta.is_dir() {
                if !owner_of(&path).exists() {
                    repos.extend(common_dir(&path));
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
            let Some(owner) = std::fs::read_to_string(&path)
                .ok()
                .and_then(|text| text.trim().parse::<u32>().ok())
            else {
                continue;
            };
            if notchling_engine::delegate::record::pid_alive(owner) {
                continue;
            }
            if dir
                .symlink_metadata()
                .is_ok_and(|m| m.is_dir() && !m.file_type().is_symlink())
            {
                repos.extend(common_dir(&dir));
                let _ = std::fs::remove_dir_all(&dir);
            }
            let _ = std::fs::remove_file(&path);
        }
        for repo in repos {
            let dir = repo.to_string_lossy().into_owned();
            let mut argv = safe_git();
            argv.extend(["--git-dir".into(), dir, "worktree".into(), "prune".into()]);
            self.runner.run(&call(argv));
        }
    }

    fn base(&self, root: &Path) -> Option<String> {
        let named = self.runner.run(&call(git(
            root,
            &["symbolic-ref", "--short", "refs/remotes/origin/HEAD"],
        )));
        let name = named.out.trim();
        (named.code == 0
            && name.len() > "origin/".len()
            && name.starts_with("origin/")
            && !name.contains("..")
            && !name.starts_with('-'))
        .then(|| name.to_string())
    }

    pub fn claim(&self, request: &ReproRequest) -> std::io::Result<PathBuf> {
        let safe: String = request
            .project
            .chars()
            .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
            .take(40)
            .collect();
        std::fs::create_dir_all(&self.work_root)?;
        let mut pending = tempfile::Builder::new()
            .prefix(".claim-")
            .tempfile_in(&self.work_root)?;
        pending.write_all(std::process::id().to_string().as_bytes())?;
        pending.as_file().sync_all()?;
        let id = notchling_engine::bridge::net::crypto::uuid_v4()
            .map_err(|_| std::io::Error::other("claim"))?;
        let dir = self
            .work_root
            .join(format!("{safe}-{}-{}", request.number, &id[..12]));
        let owner = owner_of(&dir);
        pending.persist_noclobber(&owner).map_err(|e| e.error)?;
        if let Err(error) = std::fs::create_dir(&dir) {
            let _ = std::fs::remove_file(&owner);
            return Err(error);
        }
        Ok(dir)
    }
}

fn common_dir(tree: &Path) -> Option<PathBuf> {
    let text = std::fs::read_to_string(tree.join(".git")).ok()?;
    let gitdir = PathBuf::from(text.trim().strip_prefix("gitdir:")?.trim());
    let worktrees = gitdir.parent()?;
    (worktrees.file_name()? == "worktrees").then(|| worktrees.parent().map(Path::to_path_buf))?
}

const OWNER_SUFFIX: &str = ".owner";

fn owner_of(dir: &Path) -> PathBuf {
    let mut name = dir.as_os_str().to_os_string();
    name.push(OWNER_SUFFIX);
    PathBuf::from(name)
}

impl ReproTrees for GitTrees {
    fn head(&self, dir: &Path) -> Option<String> {
        let head = self.runner.run(&call(git(dir, &["rev-parse", "HEAD"])));
        let sha = head.out.trim();
        (head.code == 0 && notchling_work::bots::publish_text::valid_sha(sha))
            .then(|| sha.to_owned())
    }

    fn make(&self, request: &ReproRequest) -> Result<PathBuf, ReproError> {
        let root = Path::new(&request.root);
        if !self.gate.allows(self.runner.as_ref()) {
            return Err(ReproError::Unavailable);
        }
        self.swept.call_once(|| self.sweep());
        self.runner.run(&call(git(root, &["worktree", "prune"])));
        let base = self.base(root).ok_or(ReproError::Unavailable)?;
        let dir = self.claim(request).map_err(|_| ReproError::Unavailable)?;
        let path = dir.to_string_lossy().into_owned();
        let made = guarded(
            self.runner.as_ref(),
            root,
            &["worktree", "add", "--detach", &path, &base],
        )
        .map(|argv| self.runner.run(&call(argv)));
        if made.is_none_or(|made| made.code != 0) {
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

fn judged(test: &str, step: &StepResult) -> TestRun {
    if sandbox_refused(step) {
        return TestRun::Refused;
    }
    classify(test, step.verdict, step.exit, &step.output)
}

fn fetched(step: &StepResult, printed: &str, made: &Path) -> Result<Option<String>, TestRun> {
    if sandbox_refused(step) {
        return Err(TestRun::Refused);
    }
    if step.verdict != Verdict::Pass || step.exit != Some(0) {
        return Err(TestRun::Broken);
    }
    if printed.trim().is_empty() {
        return Ok(None);
    }
    let config = vendored_config(printed, made).ok_or(TestRun::Broken)?;
    Ok(Some(config))
}

pub fn test_argv(dir: &Path, test: &str) -> Option<Vec<String>> {
    dir.join("Cargo.toml").is_file().then(|| {
        let package = installed_in(dir, test);
        let mut argv = vec!["cargo", "test", "--offline", "--locked"];
        if let Some(package) = package.as_deref() {
            argv.extend(["-p", package]);
        }
        argv.extend(["--test", test, "--", "--exact", test]);
        argv.iter().map(|s| s.to_string()).collect()
    })
}

type Env<'a> = &'a dyn Fn(&str) -> Option<String>;
type RunStep = dyn Fn(&ResolvedSet, &RunPlan, Duration, Env<'_>, &dyn Fn() -> bool) -> StepResult
    + Send
    + Sync;

pub struct GitRun {
    runner: Arc<dyn Runner>,
    scratch: PathBuf,
    deny: Vec<PathBuf>,
    pids: Pids,
    sandbox: bool,
    step: Box<RunStep>,
    swept: Once,
}

fn private_run(root: &Path) -> std::io::Result<tempfile::TempDir> {
    std::fs::create_dir_all(root)?;
    let mut builder = tempfile::Builder::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        builder.permissions(std::fs::Permissions::from_mode(0o700));
    }
    builder.prefix(RUN_PREFIX).tempdir_in(root)
}

impl GitRun {
    pub fn new(
        runner: Arc<dyn Runner>,
        scratch: PathBuf,
        deny: Vec<PathBuf>,
        pids: Pids,
    ) -> GitRun {
        GitRun {
            runner,
            scratch,
            deny,
            pids,
            sandbox: sandbox_available(),
            step: Box::new(|set, plan, limit, env, stop| {
                run_step_until(set, 0, plan, &[], limit, env, stop)
            }),
            swept: Once::new(),
        }
    }

    pub fn sweep(&self) {
        self.swept.call_once(|| {
            if end_boxed(&self.scratch, &self.pids) == 0 {
                clear_runs(&self.scratch);
            }
        });
    }

    pub fn sandboxed(mut self, sandbox: bool) -> GitRun {
        self.sandbox = sandbox;
        self
    }

    pub fn plan(&self, dir: &Path, temp: PathBuf, home: PathBuf) -> RunPlan {
        let mut plan = RunPlan::new(dir.to_path_buf(), temp).in_own_folders(self.pids.clone());
        plan.home = Some(home);
        plan.sandbox = self.sandbox;
        plan.deny = self.deny.clone();
        plan.marks = Some(self.scratch.clone());
        plan
    }
}

impl GitRun {
    fn vendor(
        &self,
        plan: &RunPlan,
        limit: Duration,
        env: &dyn Fn(&str) -> Option<String>,
        stop: &dyn Fn() -> bool,
    ) -> Option<(StepResult, String)> {
        let cargo = plan.temp.join(".cargo");
        std::fs::create_dir_all(&cargo).ok()?;
        let user = env("HOME")?;
        for cache in ["registry", "git"] {
            let source = Path::new(&user).join(".cargo").join(cache);
            if source.is_dir() {
                #[cfg(unix)]
                std::os::unix::fs::symlink(source, cargo.join(cache)).ok()?;
            }
        }
        let copy = plan.temp.join(COPY);
        let argv = [
            "cargo",
            "vendor",
            "--offline",
            "--locked",
            &copy.to_string_lossy(),
        ];
        let set = ResolvedSet {
            name: REPRO_FETCH.into(),
            budget_seconds: limit.as_secs(),
            steps: vec![Step {
                id: "vendor".into(),
                run: argv.iter().map(|a| a.to_string()).collect(),
                layer: None,
                timeout_seconds: Some(limit.as_secs()),
                machines: None,
            }],
            env_pass: vec![],
            network: false,
            loopback: false,
            writes: vec![],
            scripts: BTreeMap::new(),
            ci: BTreeMap::new(),
        };
        let mut apart = tempfile::tempfile().ok()?;
        let mut plan = plan.clone();
        plan.stdout = Some(Arc::new(apart.try_clone().ok()?));
        let step = (self.step)(&set, &plan, limit, env, stop);
        for cache in ["registry", "git"] {
            let _ = std::fs::remove_file(cargo.join(cache));
        }
        let mut printed = String::new();
        apart.rewind().ok()?;
        apart.take(CONFIG_MAX).read_to_string(&mut printed).ok()?;
        Some((step, printed))
    }
}

impl ReproRun for GitRun {
    fn changed(&self, dir: &Path) -> Vec<(String, usize)> {
        let unknown = || vec![("?".to_string(), usize::MAX / 4)];
        let Some(add) = guarded(
            self.runner.as_ref(),
            dir,
            &["add", "--intent-to-add", "--all"],
        ) else {
            return unknown();
        };
        self.runner.run(&call(add));
        let Some(argv) = guarded(
            self.runner.as_ref(),
            dir,
            &[
                "diff",
                "--no-ext-diff",
                "--no-textconv",
                "--numstat",
                "HEAD",
            ],
        ) else {
            return unknown();
        };
        let diff = self.runner.run(&call(argv));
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
        self.sweep();
        let made = make_marks(&self.scratch).and_then(|()| private_run(&self.scratch));
        let Ok(scratch) = made else {
            return TestRun::Broken;
        };
        let temp = scratch.path().to_path_buf();
        let home = temp.clone();
        let plan = self.plan(dir, temp.clone(), home);
        let started = std::time::Instant::now();
        let stop = || cancel.is_cancelled();
        let env = |name: &str| std::env::var(name).ok();
        let Some((step, printed)) = self.vendor(&plan, deadline / 2, &env, &stop) else {
            return TestRun::Broken;
        };
        let vendored = match fetched(&step, &printed, &temp.join(COPY)) {
            Ok(vendored) => vendored,
            Err(run) => return run,
        };
        let config = temp.join(".cargo").join("config.toml");
        if vendored.is_some_and(|text| std::fs::write(config, text).is_err()) {
            return TestRun::Broken;
        }
        let set = ResolvedSet {
            name: REPRO.into(),
            budget_seconds: deadline.as_secs(),
            steps: vec![Step {
                id: test.to_string(),
                run: argv,
                layer: None,
                timeout_seconds: Some(deadline.as_secs()),
                machines: None,
            }],
            env_pass: vec![],
            network: false,
            loopback: false,
            writes: vec![],
            scripts: BTreeMap::new(),
            ci: BTreeMap::new(),
        };
        let source = source_of(dir, test);
        let left = deadline.saturating_sub(started.elapsed());
        let step = (self.step)(&set, &plan, left, &env, &stop);
        super::past_set_up(test, &source, &step.output, judged(test, &step))
    }
}

const ROLE: &str = WRITER_ROLES[0];

pub struct DelegateWriter {
    folders: Folders,
    make: MakeDeps,
    work_root: PathBuf,
    claude: Option<ClaudeCall>,
    limits: Option<Arc<dyn LimitsGate>>,
    picks: Kept,
    asks: FirstAsks,
    picked_under: Mutex<Option<String>>,
}

impl DelegateWriter {
    pub fn new(folders: Folders, work_root: PathBuf, claude: ClaudeCall) -> DelegateWriter {
        let made = folders.clone();
        let make: MakeDeps = Arc::new(move |stop| real::deps(&made, stop));
        DelegateWriter::with_deps(folders, make, work_root, Some(claude))
    }

    pub fn with_deps(
        folders: Folders,
        make: MakeDeps,
        work_root: PathBuf,
        claude: Option<ClaudeCall>,
    ) -> Self {
        DelegateWriter {
            folders,
            make,
            work_root,
            claude,
            limits: None,
            picks: Kept::default(),
            asks: FirstAsks::default(),
            picked_under: Mutex::default(),
        }
    }

    pub fn with_limits(mut self, limits: Arc<dyn LimitsGate>) -> Self {
        self.limits = Some(limits);
        self
    }

    fn settings_file(&self) -> PathBuf {
        self.folders.catalog_file.with_file_name("settings.json")
    }

    fn picks(&self) -> Said {
        tool_free::drop_on_new_settings(&self.picks, &self.picked_under, &self.settings_file());
        let find = || {
            let deps = writer_deps((self.make)(Arc::new(AtomicBool::new(false))));
            let ask = |deps: &Deps| tool_free::every_tool(&WRITER_ROLES, deps, keeps_tools_off);
            self.asks.asking(ROLE, &deps, ask)
        };
        self.picks.get(PICK_TTL, || self.asks.key(ROLE), find)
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
    #[serde(default)]
    package: Option<String>,
}

fn manifest_of(dir: &Path) -> Option<String> {
    std::fs::read_to_string(dir.join("Cargo.toml")).ok()
}

fn name_of(dir: &Path) -> Option<String> {
    manifest_of(dir).and_then(|text| super::remote::package_name(&text))
}

fn plain_dir_in(root: &Path, at: &Path) -> bool {
    let Ok(rest) = at.strip_prefix(root) else {
        return false;
    };
    let mut walked = root.to_path_buf();
    for part in rest.components() {
        if !matches!(part, std::path::Component::Normal(_)) {
            return false;
        }
        walked.push(part);
        if !walked
            .symlink_metadata()
            .is_ok_and(|m| m.is_dir() && !m.file_type().is_symlink())
        {
            return false;
        }
    }
    match (root.canonicalize(), at.canonicalize()) {
        (Ok(root), Ok(at)) => at.starts_with(root),
        _ => false,
    }
}

pub fn member_dirs(dir: &Path) -> Vec<PathBuf> {
    let Some(manifest) = manifest_of(dir) else {
        return Vec::new();
    };
    let from_key: Vec<&str> = manifest
        .lines()
        .skip_while(|line| !line.trim_start().starts_with("members"))
        .collect();
    let from_key = from_key.join("\n");
    let listed = from_key
        .split_once('[')
        .and_then(|(_, rest)| rest.split_once(']'))
        .map_or("", |(inside, _)| inside);
    let mut found = Vec::new();
    for entry in listed.split(',') {
        let entry = entry.trim().trim_matches('"');
        if entry.is_empty() || entry.starts_with('/') || entry.split('/').any(|p| p == "..") {
            continue;
        }
        match entry.strip_suffix("/*") {
            Some(parent) => {
                let Ok(children) = std::fs::read_dir(dir.join(parent)) else {
                    continue;
                };
                found.extend(children.flatten().map(|child| child.path()));
            }
            None => found.push(dir.join(entry)),
        }
    }
    found.retain(|at| plain_dir_in(dir, at) && name_of(at).is_some());
    found.sort();
    found
}

pub fn member_packages(dir: &Path) -> Vec<String> {
    if name_of(dir).is_some() {
        return Vec::new();
    }
    member_dirs(dir)
        .iter()
        .filter_map(|at| name_of(at))
        .collect()
}

pub fn package_dir(dir: &Path, wanted: Option<&str>) -> Option<PathBuf> {
    if manifest_of(dir).is_none() || name_of(dir).is_some() {
        return Some(dir.to_path_buf());
    }
    let members = member_dirs(dir);
    match wanted {
        Some(wanted) => members
            .into_iter()
            .find(|at| name_of(at).as_deref() == Some(wanted)),
        None => members
            .into_iter()
            .find(|at| at.join("src").join("lib.rs").is_file()),
    }
}

fn installed_in(dir: &Path, test: &str) -> Option<String> {
    member_dirs(dir)
        .into_iter()
        .find(|at| at.join("tests").join(format!("{test}.rs")).is_file())
        .and_then(|at| name_of(&at))
}

fn source_of(dir: &Path, test: &str) -> String {
    let file = Path::new("tests").join(format!("{test}.rs"));
    std::iter::once(dir.to_path_buf())
        .chain(member_dirs(dir))
        .find_map(|at| std::fs::read_to_string(at.join(&file)).ok())
        .unwrap_or_default()
}

pub fn install_test(dir: &Path, test: &str, reply: &str) -> Result<(), ReproError> {
    let TestFile { source, package } =
        serde_json::from_str(reply).map_err(|_| ReproError::Failed)?;
    if source.len() > 64 * 1024
        || source.lines().count() > super::MAX_LINES
        || !source.contains(&format!("fn {test}("))
        || !source.contains("#[test]")
        || source.contains('\0')
    {
        return Err(ReproError::Failed);
    }
    let home = package_dir(dir, package.as_deref()).ok_or(ReproError::Failed)?;
    if !plain_dir_in(dir, &home) {
        return Err(ReproError::Failed);
    }
    let tests = home.join("tests");
    match std::fs::create_dir(&tests) {
        Ok(()) => (),
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
        Err(_) => return Err(ReproError::Failed),
    }
    if !plain_dir_in(dir, &tests) {
        return Err(ReproError::Failed);
    }
    std::fs::File::create_new(tests.join(format!("{test}.rs")))
        .and_then(|mut f| f.write_all(source.as_bytes()))
        .map_err(|_| ReproError::Failed)
}

impl ReproWriter for DelegateWriter {
    fn enforced(&self) -> bool {
        self.picks().can_start_later()
    }

    fn held(&self) -> Option<String> {
        let said = self.picks();
        let picks = said.plain();
        if picks.is_empty() {
            let none = t::delegate::pool_none_has_room();
            return said.waits.then(|| none.to_string());
        }
        let cant = tool_free::CantDo {
            confine: t::bots::verify_held_cant_confine(),
            model: t::bots::verify_held_no_model(),
        };
        let allowed = |pick: &Pick| tool_free::start_check(self.limits.as_ref(), pick);
        let file = self.settings_file();
        tool_free::why_none_can(&file, &picks, keeps_tools_off, allowed, cant)
    }

    fn write(
        &self,
        dir: &Path,
        test: &str,
        brief: &str,
        budget: Duration,
        cancel: &CancelToken,
    ) -> Result<(), ReproError> {
        let Said { picks, waits } = self.picks();
        if picks.is_empty() {
            return Err(match waits {
                true => ReproError::NoRoom,
                false => ReproError::Unavailable,
            });
        }
        let run = fence_token()
            .and_then(|token| RunDir::create(&self.work_root, &token))
            .ok_or(ReproError::Failed)?;
        let (prompt, empty) = (run.prompt(), run.empty());
        std::fs::File::create_new(&prompt)
            .and_then(|mut file| file.write_all(brief.as_bytes()))
            .map_err(|_| ReproError::Failed)?;
        let started = std::time::Instant::now();
        let (mut refused, mut full, mut hit, mut ran) = (false, false, false, false);
        for decided in &picks {
            let pick = &decided.pick;
            if tool_free::start_check(self.limits.as_ref(), pick).is_err() {
                refused = true;
                continue;
            }
            let left = budget.saturating_sub(started.elapsed());
            if left.is_zero() {
                break;
            }
            let stop = Arc::new(AtomicBool::new(false));
            let mut deps = writer_deps((self.make)(stop.clone()));
            let _seat = match tool_free::seat(self.claude.as_ref(), decided, &mut deps, left) {
                Ok(seat) => seat,
                Err(why) => {
                    full |= deps.new_choice && matches!(why, Unseated::Limit { .. });
                    continue;
                }
            };
            let mut args = writer_args(pick, &empty, &prompt, left);
            args.extend(decided.asked.flags());
            let ctx = Context {
                cwd: &empty,
                home: Some(&self.folders.home),
                depth: None,
                record: None,
            };
            let done = AtomicBool::new(false);
            let over = AtomicBool::new(false);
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
            let no_turn = decided.asked.role.is_some() && tool_free::never_started(&out);
            if !no_turn {
                self.asks.starts();
            }
            if cancel.is_cancelled() {
                return Err(ReproError::Cancelled);
            }
            if no_turn {
                full = true;
                continue;
            }
            if over.load(Ordering::SeqCst) {
                return Err(ReproError::Failed);
            }
            let reply = reply_text(&String::from_utf8_lossy(&out), crate::acting_ops::now_ms());
            if matches!(
                reply,
                Err(ReviewError::Limit { .. } | ReviewError::ReplyLimit { .. })
            ) {
                hit = true;
                continue;
            }
            ran = true;
            if code != 0 {
                continue;
            }
            let reply = reply.map_err(|_| ReproError::Failed)?;
            return install_test(dir, test, &reply);
        }
        if full {
            *self.picks.0.lock().unwrap_or_else(|e| e.into_inner()) = None;
        }
        Err(match (ran, hit, refused) {
            (false, true, _) => ReproError::Limited,
            (false, false, _) if full => ReproError::NoRoom,
            (false, false, true) => ReproError::Unavailable,
            _ => ReproError::Failed,
        })
    }
}

pub fn writer_deps(
    deps: notchling_engine::delegate::deps::Deps,
) -> notchling_engine::delegate::deps::Deps {
    let mut deps = confine(deps);
    deps.network = false;
    deps
}

#[path = "verify_repro_scratch.rs"]
mod scratch;
use scratch::{clear_runs, vendored_config, RUN_PREFIX};

#[cfg(test)]
#[path = "verify_repro_real_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "verify_repro_vendor_tests.rs"]
mod vendor_tests;
