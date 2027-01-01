use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::Duration;

use notchling_engine::text::safe_name;
use notchling_locale as t;
use notchling_platform::caller_env::DEVELOPER_FOLDERS;
use notchling_platform::load::{Load, LoadSampler};
use notchling_work::bots::check_job::{self, MAX_FILE, MAX_TIMEOUT_S, RESULT_FILE};
use notchling_work::bots::check_rows::CheckKey;
use notchling_work::bots::outputs::OutputStore;
use notchling_work::bots::proof::{CheckKind, CheckResult, CheckStep, CheckV1, ResultV1, TestKind};
use notchling_work::bots::BotStore;
use notchling_work::checks::bot_box::{end_boxed, make_marks, mark_of, rules};
use notchling_work::checks::config::{ResolvedSet, Step, BOT_CHECK};
use notchling_work::checks::pids::Pids;
use notchling_work::checks::runner::{
    run_step_until, sandbox_available, RunPlan, StepResult, Verdict,
};

use crate::bots_build_ports::{BuildFailure, CheckRequest, Checks, ChecksResult, Short};
use crate::bots_checks::{failure, keep_result, logs_of, Bundler, Kept, WAIT_GRACE_S};
use crate::bots_loop::Sweep;
use crate::bots_recipe::CancelToken;
use crate::bots_verify_repro::real::fence_for;
use crate::disk::{FreeSpace, Space, Statvfs, GB};

#[path = "checks_here_short.rs"]
mod short;

pub use short::short_root;
use short::{remove_left, ShortFolder};

const RUNNER: &str = include_str!("../../../../tools/agents/check_runner.py");
const RUN_HERE: &str = include_str!("../../../../tools/agents/check_here.py");
const RUN_HERE_FILE: &str = "check_here.py";
const RULES_FILE: &str = "box.sb";
const NICE: &str = "/usr/bin/nice";
const PYTHON: &str = "/usr/bin/python3";
const PREFIXES: [&str; 2] = ["/opt/homebrew", "/usr/local"];
const MADE_WITH: [&str; 3] = ["git", "python3", "clang"];
const MIN_FREE_GB: u64 = 35;
const MIN_FREE_ONCE_BUILT_GB: u64 = 24;
const MEMORY_FULL_PCT: u64 = 85;
const WARM_KEPT_MS: i64 = 7 * 86_400_000;
const WARM_KEPT: usize = 2;
const FETCH_S: u64 = 1_800;
const WARM_S: u64 = 3_600;
const STAGE_S: u64 = 600;
const SLOW_TIMES: u64 = 3;
const LATE: i32 = 3;
const TIDY_EVERY_MS: i64 = 10 * 60_000;
const SLOT_POLL: Duration = Duration::from_millis(250);
const LOCKS_KEPT: usize = 2;
const WARM_FILE: &str = "made.json";
pub const NEEDS_NETWORK: &str = "needs_network";
pub const SLOW_HERE: &str = "check_slow_here";
pub const SLOW_STEPS: [(&str, &str); 6] = [
    ("base", "check_slow_here_base"),
    ("repro_main", "check_slow_here_repro_main"),
    ("repro_branch", "check_slow_here_repro_branch"),
    ("full", "check_slow_here_full"),
    ("docs", "check_slow_here_docs"),
    ("", SLOW_HERE),
];
pub const LEFTOVER: &str = "check_leftover";
pub const FETCH_FAILED: &str = "check_fetch_failed";
pub const RUNNER_ERROR: &str = "check_runner_error";
pub const DISK_FULL: &str = "check_disk_full";
pub const TOO_BIG_HERE: &str = "check_too_big_here";
pub const NEEDS_PACKAGES: &str = "check_needs_packages";
pub const OLD_CACHE: &str = "check_old_cache";
const OFFLINE: &str = "offline";
const TOO_BIG: &str = "too_big";
const SHORT_NOTES: &str = "short";
const OWN_FOLDERS: [&str; 5] = ["jobs", "warm", "cache", "known", SHORT_NOTES];

pub type Clock = Arc<dyn Fn() -> i64 + Send + Sync>;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    Fetch,
    Warm,
    Check,
}

impl Phase {
    fn word(self) -> &'static str {
        match self {
            Self::Fetch => "fetch",
            Self::Warm => "warm",
            Self::Check => "check",
        }
    }
}

pub struct HereRun<'a> {
    pub phase: Phase,
    pub folder: &'a Path,
    pub argv: Vec<String>,
    pub writes: Vec<PathBuf>,
    pub limit: Duration,
}

pub trait Sandbox: Send + Sync {
    fn missing(&self) -> Vec<&'static str>;
    fn run(&self, run: &HereRun<'_>, stop: &dyn Fn() -> bool) -> StepResult;
    fn end_left(&self, root: &Path) -> usize;
}

pub trait Room: Send + Sync {
    fn short(&self, at: &Path) -> Option<Short>;
    fn full_once_built(&self, at: &Path) -> bool {
        self.short(at) == Some(Short::Disk)
    }
}

pub struct MacRoom;

pub(crate) fn full_once_built(space: Option<Space>) -> bool {
    under(space, MIN_FREE_ONCE_BUILT_GB)
}

fn under(space: Option<Space>, gb: u64) -> bool {
    space.is_some_and(|s| s.free < gb * GB)
}

pub(crate) fn short_of(space: Option<Space>, load: Option<Load>) -> Option<Short> {
    let full = load.is_some_and(|l| {
        l.mem_total_mb > 0 && l.mem_used_mb * 100 >= l.mem_total_mb * MEMORY_FULL_PCT
    });
    if full {
        return Some(Short::Memory);
    }
    under(space, MIN_FREE_GB).then_some(Short::Disk)
}

impl Room for MacRoom {
    fn short(&self, at: &Path) -> Option<Short> {
        short_of(Statvfs.space(at), LoadSampler::new().sample().ok())
    }

    fn full_once_built(&self, at: &Path) -> bool {
        full_once_built(Statvfs.space(at))
    }
}

fn entries(dir: &Path) -> Vec<PathBuf> {
    std::fs::read_dir(dir)
        .map(|all| all.flatten().map(|e| e.path()).collect())
        .unwrap_or_default()
}

fn named(path: &Path) -> &str {
    path.file_name().and_then(|n| n.to_str()).unwrap_or("")
}

pub fn slow_here(step: &str) -> &'static str {
    let known = SLOW_STEPS.iter().find(|(name, _)| *name == step);
    known.map_or(SLOW_HERE, |(_, reason)| reason)
}

struct Trouble {
    reason: &'static str,
    said: Option<(String, Vec<u8>)>,
    rebuild: bool,
}

impl From<BuildFailure> for Trouble {
    fn from(failed: BuildFailure) -> Trouble {
        Trouble {
            reason: failed.reason,
            said: None,
            rebuild: false,
        }
    }
}

impl Trouble {
    fn of(reason: &'static str, phase: Phase, ran: StepResult) -> Trouble {
        Trouble {
            reason,
            said: Some((format!("{}.log", phase.word()), ran.output.into_bytes())),
            rebuild: false,
        }
    }
}

type Ran = Result<Option<(ResultV1, Vec<String>)>, Trouble>;

fn last_line(output: &str) -> &str {
    let lines = output.lines().rev().map(str::trim);
    lines.into_iter().find(|l| !l.is_empty()).unwrap_or("")
}

fn fetch_trouble(ran: &StepResult) -> &'static str {
    match last_line(&ran.output) {
        _ if ran.verdict == Verdict::Error => RUNNER_ERROR,
        OFFLINE => NEEDS_NETWORK,
        check_job::DISK_FULL => DISK_FULL,
        check_job::RUNNER_ERROR => RUNNER_ERROR,
        _ => FETCH_FAILED,
    }
}

fn warm_trouble(ran: &StepResult) -> Option<&'static str> {
    match last_line(&ran.output) {
        _ if ran.verdict == Verdict::Pass => None,
        _ if ran.verdict == Verdict::Timeout || ran.exit == Some(LATE) => Some(slow_here("base")),
        _ if ran.verdict == Verdict::Error => Some(RUNNER_ERROR),
        check_job::RUNNER_ERROR => Some(RUNNER_ERROR),
        check_job::DISK_FULL => Some(DISK_FULL),
        TOO_BIG => Some(TOO_BIG_HERE),
        _ => None,
    }
}

pub(crate) fn fence(home: &Path, data: &Path, root: &Path) -> Vec<PathBuf> {
    let shut = |dir: &Path, open: &[&str]| -> Vec<PathBuf> {
        entries(dir)
            .into_iter()
            .filter(|p| !p.is_symlink() && !root.starts_with(p) && !open.contains(&named(p)))
            .collect()
    };
    let mut deny = fence_for(home, data);
    deny.extend(shut(home, &[".cargo", ".rustup"]));
    deny.extend(shut(&home.join(".cargo"), &["bin", "registry", "git"]));
    let above = root.ancestors().skip(1);
    for dir in above.take_while(|dir| dir.starts_with(home) && *dir != home) {
        deny.extend(shut(dir, &[]));
    }
    deny.retain(|p| !root.starts_with(p));
    deny.sort();
    deny.dedup();
    deny
}

pub(crate) fn lacking(programs: &[&'static str], roots: &[PathBuf]) -> Vec<&'static str> {
    let there = |program: &str| roots.iter().any(|r| r.join("bin").join(program).is_file());
    programs.iter().filter(|p| !there(p)).copied().collect()
}

pub struct MacSandbox {
    home: PathBuf,
    data: PathBuf,
    root: PathBuf,
    pids: Pids,
}

impl MacSandbox {
    pub fn new(home: PathBuf, data: PathBuf, root: PathBuf, pids: Pids) -> MacSandbox {
        MacSandbox {
            home,
            data,
            root,
            pids,
        }
    }

    fn start(&self, run: &HereRun<'_>, stop: &dyn Fn() -> bool) -> StepResult {
        let fetches = run.phase == Phase::Fetch;
        let set = ResolvedSet {
            name: BOT_CHECK.into(),
            budget_seconds: run.limit.as_secs(),
            steps: vec![Step {
                id: BOT_CHECK.into(),
                run: run.argv.clone(),
                layer: None,
                timeout_seconds: Some(run.limit.as_secs()),
                machines: None,
            }],
            env_pass: Vec::new(),
            network: fetches,
            loopback: false,
            writes: Vec::new(),
            scripts: Default::default(),
            ci: Default::default(),
        };
        let root = std::fs::canonicalize(&self.root).unwrap_or_else(|_| self.root.clone());
        let mut plan = RunPlan::new(run.folder.to_path_buf(), run.folder.join("tmp"))
            .in_own_folders(self.pids.clone());
        plan.sandbox = fetches;
        plan.deny = fence(&self.home, &self.data, &root);
        let done = run_step_until(&set, 0, &plan, &run.writes, run.limit, &|_| None, stop);
        if !fetches {
            end_boxed(&root, &self.pids);
        }
        done
    }
}

impl Sandbox for MacSandbox {
    fn missing(&self) -> Vec<&'static str> {
        let developer = DEVELOPER_FOLDERS.map(|d| Path::new(d).join("usr"));
        let mut cargo = vec![self.home.join(".cargo")];
        cargo.extend(PREFIXES.map(PathBuf::from));
        let mut missing = lacking(&["cargo"], &cargo);
        missing.extend(lacking(&MADE_WITH, &developer));
        if !sandbox_available() {
            missing.push("sandbox-exec");
        }
        missing
    }

    fn run(&self, run: &HereRun<'_>, stop: &dyn Fn() -> bool) -> StepResult {
        self.start(run, stop)
    }

    fn end_left(&self, root: &Path) -> usize {
        end_boxed(root, &self.pids)
    }
}

pub struct HereParts {
    pub store: Arc<BotStore>,
    pub outputs: Arc<OutputStore>,
    pub bundler: Arc<dyn Bundler>,
    pub sandbox: Arc<dyn Sandbox>,
    pub room: Arc<dyn Room>,
    pub root: PathBuf,
    pub short: PathBuf,
    pub home: PathBuf,
    pub now: Clock,
}

pub struct MacChecks {
    parts: HereParts,
    busy: Mutex<bool>,
    freed: Condvar,
    preparing: Mutex<Option<String>>,
}

struct Slot<'a>(&'a MacChecks);

impl Drop for Slot<'_> {
    fn drop(&mut self) {
        *self.0.busy() = false;
        self.0.freed.notify_all();
    }
}

struct Job(PathBuf, ShortFolder);

impl Job {
    fn new(root: &Path, parent: &Path) -> Result<Job, BuildFailure> {
        let short = ShortFolder::new(&root.join(SHORT_NOTES), parent).map_err(scratch)?;
        let jobs = root.join("jobs");
        std::fs::create_dir_all(&jobs).map_err(scratch)?;
        let name = notchling_engine::bridge::net::crypto::uuid_v4()
            .map_err(|_| failure("scratch_failed"))?;
        let folder = jobs.join(name);
        std::fs::create_dir(&folder).map_err(scratch)?;
        Ok(Job(folder, short))
    }
}

impl Drop for Job {
    fn drop(&mut self) {
        let _ = remove_tree(&self.0);
    }
}

#[cfg(unix)]
fn remove_tree(path: &Path) -> std::io::Result<()> {
    notchling_work::checks::clear::remove_tree(path)
}

#[cfg(not(unix))]
fn remove_tree(path: &Path) -> std::io::Result<()> {
    std::fs::remove_dir_all(path)
}

fn made_ms(file: &Path) -> Option<i64> {
    let made = std::fs::symlink_metadata(file).ok()?.modified().ok()?;
    let since = made.duration_since(std::time::UNIX_EPOCH).ok()?;
    i64::try_from(since.as_millis()).ok()
}

fn keep_newest(folder: &Path, file: &str, most: usize, oldest: i64) -> bool {
    let (mut whole, mut drop) = (Vec::new(), Vec::new());
    for dir in entries(folder) {
        match made_ms(&dir.join(file)) {
            Some(made) if made > oldest && !named(&dir).starts_with('.') => whole.push((made, dir)),
            _ => drop.push(dir),
        }
    }
    whole.sort_by_key(|(made, _)| std::cmp::Reverse(*made));
    drop.extend(whole.into_iter().skip(most).map(|(_, dir)| dir));
    let failed = drop.iter().filter(|dir| remove_tree(dir).is_err());
    failed.count() == 0
}

fn scratch(error: impl Into<std::io::Error>) -> BuildFailure {
    match error.into().kind() {
        std::io::ErrorKind::StorageFull => failure(DISK_FULL),
        _ => failure("scratch_failed"),
    }
}

#[cfg(unix)]
fn read_out(out: &Path, name: &str) -> Option<Vec<u8>> {
    use std::io::Read;
    use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
    let path = out.join(name);
    if std::fs::canonicalize(out).ok()? != out {
        return None;
    }
    let file = std::fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(path)
        .ok()?;
    let meta = file.metadata().ok()?;
    if !meta.is_file() || meta.nlink() != 1 || meta.len() > MAX_FILE {
        return None;
    }
    let mut bytes = Vec::new();
    file.take(MAX_FILE).read_to_end(&mut bytes).ok()?;
    Some(bytes)
}

#[cfg(not(unix))]
fn read_out(_out: &Path, _name: &str) -> Option<Vec<u8>> {
    None
}

impl MacChecks {
    pub fn new(parts: HereParts) -> Arc<MacChecks> {
        Arc::new(MacChecks {
            parts,
            busy: Mutex::new(false),
            freed: Condvar::new(),
            preparing: Mutex::new(None),
        })
    }

    pub fn ready(&self) -> bool {
        self.missing().is_empty()
    }

    pub fn missing(&self) -> Vec<&'static str> {
        self.parts.sandbox.missing()
    }

    fn edits_locks(&self, request: &CheckRequest, lacks: Option<Packages>) -> bool {
        let locks = |at: &str| self.parts.bundler.locks(&request.clone, at);
        let change = &request.manifest;
        let (Ok(base), Ok(head)) = (locks(&change.base), locks(&change.sha)) else {
            return false;
        };
        let (cargo, phone) = (base.cargo != head.cargo, base.r#pub != head.r#pub);
        match lacks {
            Some(Packages::Cargo) => cargo,
            Some(Packages::Pub) => phone,
            None => cargo || phone,
        }
    }

    pub(crate) fn prepares(&self, item: &str) -> bool {
        self.preparing().as_deref() == Some(item)
    }

    fn preparing(&self) -> MutexGuard<'_, Option<String>> {
        self.preparing.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn busy(&self) -> MutexGuard<'_, bool> {
        self.busy.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn slot(&self, cancel: &CancelToken) -> Option<Slot<'_>> {
        let mut busy = self.busy();
        while *busy && !cancel.is_cancelled() {
            busy = self
                .freed
                .wait_timeout(busy, SLOT_POLL)
                .unwrap_or_else(|e| e.into_inner())
                .0;
        }
        if cancel.is_cancelled() {
            return None;
        }
        *busy = true;
        Some(Slot(self))
    }

    pub fn tidy(&self, now: i64) {
        {
            let mut busy = self.busy();
            if *busy {
                return;
            }
            *busy = true;
        }
        let _slot = Slot(self);
        self.clean(now);
    }

    fn clean(&self, now: i64) -> bool {
        let root = &self.parts.root;
        if root.is_symlink() {
            return false;
        }
        if !root.is_dir() {
            return true;
        }
        let mut gone = self.parts.sandbox.end_left(root) == 0;
        for own in OWN_FOLDERS.map(|name| root.join(name)) {
            gone &= !own.is_symlink() || remove_tree(&own).is_ok();
        }
        gone &= remove_left(&root.join(SHORT_NOTES), &self.parts.short);
        let old_build = root.join("build");
        for left in entries(&root.join("jobs")).into_iter().chain([old_build]) {
            gone &= remove_tree(&left).is_ok();
        }
        gone &= keep_newest(
            &root.join("warm"),
            WARM_FILE,
            WARM_KEPT,
            now.saturating_sub(WARM_KEPT_MS),
        );
        gone & keep_newest(&root.join("cache"), "locks.json", LOCKS_KEPT, i64::MIN)
    }

    fn short(&self, root: &Path) -> Option<Short> {
        let short = self.parts.room.short(root)?;
        let warm = root.join("warm");
        if short != Short::Disk || entries(&warm).is_empty() {
            return Some(short);
        }
        if !self.parts.room.full_once_built(root) {
            return None;
        }
        for built in entries(&warm) {
            let _ = remove_tree(&built);
        }
        self.parts.room.short(root)
    }

    fn argv(&self, Job(job, short): &Job, root: &Path, phase: Phase) -> Vec<String> {
        let half = std::thread::available_parallelism().map_or(1, |n| (n.get() / 2).max(1));
        let mut argv: Vec<String> = [NICE, "-n", "10", PYTHON, "-I"]
            .iter()
            .map(|a| a.to_string())
            .collect();
        argv.push(job.join(RUN_HERE_FILE).to_string_lossy().into_owned());
        argv.push(phase.word().to_string());
        for (flag, path) in [
            ("--job", job.clone()),
            ("--cache", root.join("cache")),
            ("--warm", root.join("warm")),
            ("--known", root.join("known")),
            ("--home", self.parts.home.clone()),
            ("--box", job.join(RULES_FILE)),
            ("--mark", mark_of(root)),
            ("--short", short.at.clone()),
        ] {
            argv.extend([flag.to_string(), path.to_string_lossy().into_owned()]);
        }
        argv.extend(["--jobs".into(), half.to_string()]);
        argv.extend(["--parent".into(), std::process::id().to_string()]);
        argv
    }

    fn stage(
        &self,
        request: &CheckRequest,
        manifest: &CheckV1,
        job: &Path,
    ) -> Result<(), BuildFailure> {
        for made in ["out", "tmp"] {
            std::fs::create_dir(job.join(made)).map_err(scratch)?;
        }
        let text = serde_json::to_vec(manifest).map_err(|_| failure("scratch_failed"))?;
        std::fs::write(job.join("check.json"), text).map_err(scratch)?;
        std::fs::write(job.join("check_runner.py"), RUNNER).map_err(scratch)?;
        std::fs::write(job.join(RUN_HERE_FILE), RUN_HERE).map_err(scratch)?;
        std::fs::write(job.join(RULES_FILE), rules()).map_err(scratch)?;
        self.parts
            .bundler
            .bundle(
                &request.clone,
                &manifest.sha,
                &manifest.base,
                &manifest.job,
                &job.join("code.bundle"),
            )
            .map_err(failure)
    }

    fn step(
        &self,
        phase: Phase,
        job: &Job,
        root: &Path,
        limit_s: u64,
        cancel: &CancelToken,
    ) -> StepResult {
        let run = HereRun {
            phase,
            folder: &job.0,
            argv: self.argv(job, root, phase),
            writes: match phase {
                Phase::Fetch => vec![root.join("cache")],
                Phase::Warm | Phase::Check => Vec::new(),
            },
            limit: Duration::from_secs(limit_s + WAIT_GRACE_S),
        };
        self.parts.sandbox.run(&run, &|| cancel.is_cancelled())
    }

    fn prepare(&self, job: &Job, root: &Path, cancel: &CancelToken) -> Result<(), Trouble> {
        let fetched = self.step(Phase::Fetch, job, root, FETCH_S, cancel);
        if fetched.verdict != Verdict::Pass {
            return Err(Trouble::of(fetch_trouble(&fetched), Phase::Fetch, fetched));
        }
        let warmed = self.step(Phase::Warm, job, root, WARM_S + 2 * STAGE_S, cancel);
        match warm_trouble(&warmed) {
            Some(reason) => {
                let mut failed = Trouble::of(reason, Phase::Warm, warmed);
                failed.rebuild = reason == RUNNER_ERROR;
                Err(failed)
            }
            None => Ok(()),
        }
    }

    fn own_trouble(&self, job: &Job, result: &ResultV1) -> Option<Trouble> {
        let late = |step: &&CheckStep| step.result == CheckResult::Timeout;
        let damaged = |step: &&CheckStep| step.name == check_job::WARM_DAMAGED;
        let found = |reason, rebuild, step: &CheckStep| Trouble {
            reason,
            said: read_out(&job.0.join("out"), &step.log).map(|log| (step.log.clone(), log)),
            rebuild,
        };
        let steps = &result.steps;
        let slow = |step: &CheckStep| found(slow_here(&step.name), false, step);
        let broken = |step: &CheckStep| found(RUNNER_ERROR, true, step);
        let late = steps.iter().find(late).map(slow);
        late.or_else(|| steps.iter().find(damaged).map(broken))
    }

    fn run_in(&self, request: &CheckRequest, root: &Path, cancel: &CancelToken) -> Ran {
        let mut manifest = request.manifest.clone();
        manifest.timeout_s = (manifest.timeout_s * SLOW_TIMES).min(MAX_TIMEOUT_S);
        manifest.lock = self
            .parts
            .bundler
            .locks(&request.clone, &manifest.sha)
            .map_err(failure)?;
        for made in ["cache", "warm"] {
            std::fs::create_dir_all(root.join(made)).map_err(scratch)?;
        }
        make_marks(root).map_err(scratch)?;
        let job = Job::new(root, &self.parts.short)?;
        self.stage(request, &manifest, &job.0)?;
        *self.preparing() = Some(request.item.item.clone());
        let prepared = self.prepare(&job, root, cancel);
        *self.preparing() = None;
        if cancel.is_cancelled() {
            return Ok(None);
        }
        prepared?;
        if self.parts.room.full_once_built(root) {
            return Err(failure(DISK_FULL).into());
        }
        let kinds = manifest.kinds.len() as u64;
        let most = (kinds + 2) * (manifest.timeout_s + STAGE_S) + STAGE_S;
        let ran = self.step(Phase::Check, &job, root, most, cancel);
        if cancel.is_cancelled() {
            return Ok(None);
        }
        match (ran.verdict, last_line(&ran.output)) {
            (Verdict::Pass, _) => {}
            (Verdict::Timeout, _) => {
                let first = manifest.kinds.first().map_or("", |kind| kind.as_str());
                return Err(Trouble::of(slow_here(first), Phase::Check, ran));
            }
            (_, check_job::DISK_FULL) => {
                return Err(Trouble::of(DISK_FULL, Phase::Check, ran));
            }
            _ => return Err(Trouble::of(RUNNER_ERROR, Phase::Check, ran)),
        }
        let result: ResultV1 = read_out(&job.0.join("out"), RESULT_FILE)
            .and_then(|text| serde_json::from_slice(&text).ok())
            .ok_or(failure("bad_result"))?;
        result
            .validate_for(&manifest)
            .map_err(|_| failure("bad_result"))?;
        if let Some(trouble) = self.own_trouble(&job, &result) {
            return Err(trouble);
        }
        let logs = logs_of(&result)
            .into_iter()
            .map(|name| read_out(&job.0.join("out"), &name).map(|bytes| (name, bytes)))
            .collect::<Option<Vec<_>>>()
            .ok_or(failure("files_failed"))?;
        let kept = self.kept();
        let ids = kept
            .logs(request, &manifest, &result, logs)
            .map_err(|_| failure("check_failed"))?;
        Ok(Some((result, ids)))
    }

    fn kept(&self) -> Kept<'_> {
        Kept {
            store: &self.parts.store,
            outputs: &self.parts.outputs,
            now: (self.parts.now)(),
        }
    }

    fn run_mended(&self, request: &CheckRequest, root: &Path, cancel: &CancelToken) -> Ran {
        let first = self.run_in(request, root, cancel);
        if !first.as_ref().is_err_and(|trouble| trouble.rebuild) {
            return first;
        }
        let mut gone = self.clean((self.parts.now)());
        for built in entries(&root.join("warm")) {
            gone &= remove_tree(&built).is_ok();
        }
        if !gone {
            return Err(failure(LEFTOVER).into());
        }
        self.run_in(request, root, cancel)
    }

    fn run_check(
        &self,
        request: &CheckRequest,
        cancel: &CancelToken,
    ) -> Result<ChecksResult, BuildFailure> {
        let manifest = &request.manifest;
        manifest.validate_first().map_err(failure)?;
        if !safe_name(&request.item.item) {
            return Err(failure("bad_manifest"));
        }
        let elsewhere = |kind: &CheckKind| matches!(kind, CheckKind::Flutter | CheckKind::SelfTest);
        if !self.ready() || manifest.kinds.iter().any(elsewhere) {
            return Ok(ChecksResult::NoMachine);
        }
        let Some(_slot) = self.slot(cancel) else {
            return Ok(ChecksResult::Lost);
        };
        std::fs::create_dir_all(&self.parts.root).map_err(scratch)?;
        if self.parts.root.is_symlink() {
            return Err(failure("scratch_failed"));
        }
        if !self.clean((self.parts.now)()) {
            return Err(failure(LEFTOVER));
        }
        let root = std::fs::canonicalize(&self.parts.root).map_err(scratch)?;
        if let Some(short) = self.short(&root) {
            return Ok(ChecksResult::Short(short));
        }
        let place = t::bots::checks_this_mac();
        let key = CheckKey {
            organization: &request.item.organization,
            project: &request.item.project,
            item: &request.item.item,
            run: request.item.run.as_deref(),
            sha: &manifest.sha,
            attempt: request.attempt,
            kinds: &manifest.kinds,
        };
        let store = &self.parts.store;
        let stored = |_| failure("store_failed");
        if !store
            .begin_checks_here(key, place, &manifest.job, (self.parts.now)())
            .map_err(stored)?
        {
            return Ok(ChecksResult::NoMachine);
        }
        let _ = store.set_checks_running(key.organization, &manifest.job);
        let ran = self.run_mended(request, &root, cancel);
        let now = (self.parts.now)();
        let ended = |state: &'static str, logs: &[String]| {
            store
                .finish_checks(key, &manifest.job, |_| state, &[], logs, now)
                .map_err(stored)
        };
        match ran {
            Ok(Some((result, outputs))) => {
                keep_result(store, key, &manifest.job, &result, &outputs, now)?;
                Ok(ChecksResult::Completed {
                    node: place.to_string(),
                    result,
                    outputs,
                })
            }
            Ok(None) => {
                ended("lost", &[])?;
                Ok(ChecksResult::Lost)
            }
            Err(failed) => {
                let slow = failed.reason.starts_with(SLOW_HERE);
                let state = if slow { "timeout" } else { "failed" };
                let kept = self.kept();
                let said = failed.said.filter(|(_, log)| !log.is_empty());
                let log = said.and_then(|(name, log)| kept.log(request, &name, &log, None).ok());
                ended(state, log.as_slice())?;
                Err(failure(failed.reason))
            }
        }
    }
}

impl Checks for MacChecks {
    fn check(&self, request: CheckRequest) -> Result<ChecksResult, BuildFailure> {
        self.run_check(&request, &CancelToken::new())
    }

    fn check_until(
        &self,
        request: CheckRequest,
        cancel: &CancelToken,
    ) -> Result<ChecksResult, BuildFailure> {
        self.run_check(&request, cancel)
    }
}

pub struct PlacedChecks {
    machines: Arc<dyn Checks>,
    here: Arc<MacChecks>,
}

impl PlacedChecks {
    pub fn new(machines: Arc<dyn Checks>, here: Arc<MacChecks>) -> PlacedChecks {
        PlacedChecks { machines, here }
    }
}

impl Checks for PlacedChecks {
    fn check(&self, request: CheckRequest) -> Result<ChecksResult, BuildFailure> {
        self.check_until(request, &CancelToken::new())
    }

    fn check_until(
        &self,
        request: CheckRequest,
        cancel: &CancelToken,
    ) -> Result<ChecksResult, BuildFailure> {
        let first = self.machines.check_until(request.clone(), cancel)?;
        let old_cache = refused_at(&first).is_some_and(|at| {
            let lacks = packages_at(&request.manifest, at);
            !self.here.edits_locks(&request, lacks)
        });
        let unserved = old_cache || first == ChecksResult::NoMachine;
        if !unserved || request.only.is_some() {
            return Ok(first);
        }
        match self.here.check_until(request, cancel)? {
            ChecksResult::NoMachine if old_cache => Err(failure(OLD_CACHE)),
            here => Ok(here),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Packages {
    Cargo,
    Pub,
}

fn refused_at(ran: &ChecksResult) -> Option<usize> {
    let ChecksResult::Completed { result, .. } = ran else {
        return None;
    };
    let mut steps = result.steps.iter();
    steps.position(|step| step.name == check_job::NEEDS_NETWORK)
}

fn packages_at(manifest: &CheckV1, at: usize) -> Option<Packages> {
    let needs = |kind: &CheckKind| match (kind, manifest.test.as_ref().map(|test| test.kind)) {
        (CheckKind::Full | CheckKind::Docs, _) => Some(Packages::Cargo),
        (CheckKind::Flutter, _) => Some(Packages::Pub),
        (CheckKind::SelfTest, _) => None,
        (_, Some(TestKind::Cargo)) => Some(Packages::Cargo),
        (_, Some(TestKind::Flutter)) => Some(Packages::Pub),
        (_, Some(TestKind::Python) | None) => None,
    };
    let kinds = &manifest.kinds;
    let left = if at == 0 {
        &kinds[..]
    } else {
        kinds.get(at..=at)?
    };
    let first = needs(left.first()?);
    left.iter()
        .all(|kind| needs(kind) == first)
        .then_some(first)?
}

pub struct HereSweep(pub Arc<MacChecks>);

impl Sweep for HereSweep {
    fn sweep(&self, now_ms: i64) {
        let here = self.0.clone();
        let _ = std::thread::Builder::new()
            .name("notchling-check-tidy".into())
            .spawn(move || here.tidy(now_ms));
    }

    fn every_ms(&self) -> i64 {
        TIDY_EVERY_MS
    }
}

#[cfg(test)]
#[path = "checks_here_tests.rs"]
pub(crate) mod tests;
