use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::Duration;

use notchling_engine::text::safe_name;
use notchling_locale as t;
use notchling_platform::load::{Load, LoadSampler};
use notchling_work::bots::check_job::MAX_FILE;
use notchling_work::bots::check_rows::CheckKey;
use notchling_work::bots::outputs::OutputStore;
use notchling_work::bots::proof::{CheckKind, CheckV1, ResultV1};
use notchling_work::bots::{BotStore, State};
use notchling_work::checks::config::{ResolvedSet, Step};
use notchling_work::checks::runner::{
    end_leftovers, run_step_until, sandbox_available, RunPlan, StepResult, Verdict, BOT_CHECK,
};

use crate::bots_build_ports::{BuildFailure, CheckRequest, Checks, ChecksResult, Short};
use crate::bots_checks::{failure, keep_result, logs_of, Bundler, Kept, WAIT_GRACE_S};
use crate::bots_loop::Sweep;
use crate::bots_recipe::CancelToken;
use crate::bots_verify_repro::real::fence_for;
use crate::disk::{FreeSpace, Space, Statvfs, GB};

const RUNNER: &str = include_str!("../../../../tools/agents/check_runner.py");
const NICE: &str = "/usr/bin/nice";
const PYTHON: &str = "/usr/bin/python3";
const MIN_FREE_GB: u64 = 30;
const MEMORY_FULL_PCT: u64 = 85;
const DAY_MS: i64 = 86_400_000;
const TIDY_EVERY_MS: i64 = 10 * 60_000;
const SLOT_POLL: Duration = Duration::from_millis(250);
const LOCKS_KEPT: usize = 2;
const SINCE: &str = "since";

pub type Clock = Arc<dyn Fn() -> i64 + Send + Sync>;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    Fetch,
    Check,
}

pub struct HereRun<'a> {
    pub phase: Phase,
    pub folder: &'a Path,
    pub argv: Vec<String>,
    pub writes: Vec<PathBuf>,
    pub limit: Duration,
}

pub trait Sandbox: Send + Sync {
    fn ready(&self) -> bool;
    fn run(&self, run: &HereRun<'_>, stop: &dyn Fn() -> bool) -> StepResult;
}

pub trait Room: Send + Sync {
    fn short(&self, at: &Path) -> Option<Short>;
}

pub struct MacRoom;

pub(crate) fn short_of(space: Option<Space>, load: Option<Load>) -> Option<Short> {
    if space.is_some_and(|s| s.free < MIN_FREE_GB * GB) {
        return Some(Short::Disk);
    }
    load.is_some_and(|l| {
        l.mem_total_mb > 0 && l.mem_used_mb * 100 >= l.mem_total_mb * MEMORY_FULL_PCT
    })
    .then_some(Short::Memory)
}

impl Room for MacRoom {
    fn short(&self, at: &Path) -> Option<Short> {
        short_of(Statvfs.space(at), LoadSampler::new().sample().ok())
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

pub(crate) fn fence(home: &Path, data: &Path, root: &Path, phase: Phase) -> Vec<PathBuf> {
    let tools: &[&str] = match phase {
        Phase::Fetch => &["bin", "registry", "git"],
        Phase::Check => &["bin"],
    };
    let shut = |dir: &Path, open: &[&str]| -> Vec<PathBuf> {
        entries(dir)
            .into_iter()
            .filter(|p| !p.is_symlink() && !root.starts_with(p) && !open.contains(&named(p)))
            .collect()
    };
    let mut deny = fence_for(home, data);
    deny.extend(shut(home, &[".cargo", ".rustup"]));
    deny.extend(shut(&home.join(".cargo"), tools));
    deny.sort();
    deny.dedup();
    deny
}

pub struct MacSandbox {
    home: PathBuf,
    data: PathBuf,
    root: PathBuf,
}

impl MacSandbox {
    pub fn new(home: PathBuf, data: PathBuf, root: PathBuf) -> MacSandbox {
        MacSandbox { home, data, root }
    }

    fn start(&self, run: &HereRun<'_>, sandbox: bool, stop: &dyn Fn() -> bool) -> StepResult {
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
            network: run.phase == Phase::Fetch,
            loopback: false,
            writes: Vec::new(),
            scripts: Default::default(),
            ci: Default::default(),
        };
        let root = std::fs::canonicalize(&self.root).unwrap_or_else(|_| self.root.clone());
        let plan = RunPlan {
            project: run.folder.to_path_buf(),
            temp: run.folder.join("tmp"),
            home: None,
            sandbox,
            deny: fence(&self.home, &self.data, &root, run.phase),
            build: None,
        };
        run_step_until(&set, 0, &plan, &run.writes, run.limit, &|_| None, stop)
    }
}

impl Sandbox for MacSandbox {
    fn ready(&self) -> bool {
        sandbox_available() && Path::new(PYTHON).is_file()
    }

    fn run(&self, run: &HereRun<'_>, stop: &dyn Fn() -> bool) -> StepResult {
        self.start(run, true, stop)
    }
}

pub struct HereParts {
    pub store: Arc<BotStore>,
    pub outputs: Arc<OutputStore>,
    pub bundler: Arc<dyn Bundler>,
    pub sandbox: Arc<dyn Sandbox>,
    pub room: Arc<dyn Room>,
    pub root: PathBuf,
    pub home: PathBuf,
    pub now: Clock,
}

pub struct MacChecks {
    parts: HereParts,
    busy: Mutex<bool>,
    freed: Condvar,
}

struct Slot<'a>(&'a MacChecks);

impl Drop for Slot<'_> {
    fn drop(&mut self) {
        *self.0.busy() = false;
        self.0.freed.notify_all();
    }
}

struct Job(PathBuf);

impl Drop for Job {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn scratch<E>(_: E) -> BuildFailure {
    failure("scratch_failed")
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
        })
    }

    pub fn ready(&self) -> bool {
        self.parts.sandbox.ready()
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

    fn ended(&self, item: &str) -> bool {
        match self.parts.store.get_item(item) {
            Ok(Some(item)) => matches!(item.state, State::Done | State::Closed | State::Stuck),
            Ok(None) => true,
            Err(_) => false,
        }
    }

    fn clean(&self, now: i64) {
        let root = &self.parts.root;
        if !root.is_dir() {
            return;
        }
        end_leftovers(root);
        for job in entries(&root.join("jobs")) {
            let _ = std::fs::remove_dir_all(job);
        }
        for build in entries(&root.join("build")) {
            let since = std::fs::read_to_string(build.join(SINCE))
                .ok()
                .and_then(|text| text.trim().parse::<i64>().ok());
            let old = since.is_none_or(|at| now.saturating_sub(at) >= DAY_MS);
            if old || self.ended(named(&build)) {
                let _ = std::fs::remove_dir_all(build);
            }
        }
        let mut locks: Vec<_> = entries(&root.join("cache"))
            .into_iter()
            .map(|dir| {
                let made = std::fs::metadata(dir.join("locks.json")).and_then(|m| m.modified());
                (made.ok(), dir)
            })
            .collect();
        locks.sort_by_key(|(made, _)| std::cmp::Reverse(*made));
        for (n, (made, dir)) in locks.into_iter().enumerate() {
            if n >= LOCKS_KEPT || made.is_none() {
                let _ = std::fs::remove_dir_all(dir);
            }
        }
    }

    fn argv(&self, folder: &Path, cache: &Path, build: &Path, phase: Phase) -> Vec<String> {
        let half = std::thread::available_parallelism().map_or(1, |n| (n.get() / 2).max(1));
        let mut argv: Vec<String> = [NICE, "-n", "10", PYTHON, "-I"]
            .iter()
            .map(|a| a.to_string())
            .collect();
        let home = &self.parts.home;
        argv.push(folder.join("runner.py").to_string_lossy().into_owned());
        for (flag, path) in [
            ("--here", folder),
            ("--cache", cache),
            ("--build", build),
            ("--home", home),
        ] {
            argv.extend([flag.to_string(), path.to_string_lossy().into_owned()]);
        }
        argv.extend(["--jobs".into(), half.to_string()]);
        argv.extend(["--parent".into(), std::process::id().to_string()]);
        if phase == Phase::Fetch {
            argv.push("--fetch".into());
        }
        argv
    }

    fn stage(
        &self,
        request: &CheckRequest,
        manifest: &CheckV1,
        job: &Path,
    ) -> Result<(), BuildFailure> {
        for made in ["out", "tmp"] {
            std::fs::create_dir_all(job.join(made)).map_err(scratch)?;
        }
        let text = serde_json::to_vec(manifest).map_err(scratch)?;
        std::fs::write(job.join("check.json"), text).map_err(scratch)?;
        std::fs::write(job.join("runner.py"), RUNNER).map_err(scratch)?;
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

    fn build_folder(&self, root: &Path, item: &str) -> std::io::Result<PathBuf> {
        let own = root.join("build").join(item);
        let build = own.join("target");
        std::fs::create_dir_all(&build)?;
        if !own.join(SINCE).exists() {
            std::fs::write(own.join(SINCE), (self.parts.now)().to_string())?;
        }
        Ok(build)
    }

    fn run_in(
        &self,
        request: &CheckRequest,
        root: &Path,
        cancel: &CancelToken,
    ) -> Result<Option<(ResultV1, Vec<String>)>, BuildFailure> {
        let mut manifest = request.manifest.clone();
        manifest.lock = self
            .parts
            .bundler
            .locks(&request.clone, &manifest.sha)
            .map_err(failure)?;
        let job = Job(root.join("jobs").join(&manifest.job));
        self.stage(request, &manifest, &job.0)?;
        let build = self
            .build_folder(root, &request.item.item)
            .map_err(scratch)?;
        let cache = root.join("cache");
        std::fs::create_dir_all(&cache).map_err(scratch)?;
        let stop = || cancel.is_cancelled();
        let step = |phase, writes: &Path, limit| {
            let run = HereRun {
                phase,
                folder: &job.0,
                argv: self.argv(&job.0, &cache, &build, phase),
                writes: vec![writes.to_path_buf()],
                limit: Duration::from_secs(limit),
            };
            self.parts.sandbox.run(&run, &stop)
        };
        let fetched = step(Phase::Fetch, &cache, manifest.timeout_s);
        if cancel.is_cancelled() {
            return Ok(None);
        }
        if fetched.verdict != Verdict::Pass {
            std::fs::write(job.0.join("fetch.log"), &fetched.output).map_err(scratch)?;
        }
        let ran = step(Phase::Check, &build, manifest.timeout_s + WAIT_GRACE_S);
        if cancel.is_cancelled() {
            return Ok(None);
        }
        match ran.verdict {
            Verdict::Pass => {}
            Verdict::Timeout => return Err(failure("check_timeout")),
            _ => return Err(failure("runner_failed")),
        }
        let result: ResultV1 = ran
            .output
            .lines()
            .last()
            .and_then(|line| serde_json::from_str(line).ok())
            .ok_or(failure("bad_result"))?;
        result
            .validate_for(&manifest)
            .map_err(|_| failure("bad_result"))?;
        let logs = logs_of(&result)
            .into_iter()
            .map(|name| read_out(&job.0.join("out"), &name).map(|bytes| (name, bytes)))
            .collect::<Option<Vec<_>>>()
            .ok_or(failure("files_failed"))?;
        let ids = Kept {
            store: &self.parts.store,
            outputs: &self.parts.outputs,
            now: (self.parts.now)(),
        }
        .logs(request, &manifest, &result, logs)
        .map_err(|_| failure("check_failed"))?;
        Ok(Some((result, ids)))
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
        self.clean((self.parts.now)());
        let root = std::fs::canonicalize(&self.parts.root).map_err(scratch)?;
        if let Some(short) = self.parts.room.short(&root) {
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
        let ran = self.run_in(request, &root, cancel);
        let now = (self.parts.now)();
        let ended = |state: &'static str| {
            store
                .finish_checks(key, &manifest.job, |_| state, &[], &[], now)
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
                ended("lost")?;
                Ok(ChecksResult::Lost)
            }
            Err(failed) => {
                ended(if failed.reason == "check_timeout" {
                    "timeout"
                } else {
                    "failed"
                })?;
                Err(failed)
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
        if first != ChecksResult::NoMachine || request.only.is_some() {
            return Ok(first);
        }
        self.here.check_until(request, cancel)
    }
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
