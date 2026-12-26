use crate::consent_failure::Failure;
use crate::consent_ops::{options, retry_of, ConsentOps, Handler, Opening};
use crate::op_group::OpGroup;
use crate::setup_cards::{dry_run, fact, shown};
use crate::update_helper;
use notchling_engine::app_update::{
    self, feed, install_gate, sign, swap, DittoUnzip, Event, Gate, Phase, Stage, Unzip,
};
use notchling_engine::bridge::net::crypto::random_token;
use notchling_engine::consent::{Consent, APP_UPDATE};
use notchling_engine::machines::process::ProcessRunner;
use notchling_engine::machines::release_download::{CurlDownloads, ReleaseDownloads};
use notchling_engine::machines::runner::{Call, Runner};
use notchling_engine::outbox::State;
use notchling_engine::sessions::fresh::Process;
use notchling_events::kinds::choices::Answerer;
use notchling_local_api::{ops, ApiError, Caller, OpSpec, Tier};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock, Weak};
use std::time::{Duration, Instant};

const SIGN_SECS: u64 = 30;
const HELD_WAIT: Duration = Duration::from_secs(600);
const HELD_POLL: Duration = Duration::from_secs(2);
const NOTHING_READY: &str = "No downloaded update. Run notchling update download first.";
const NO_BUNDLE: &str = "This Notchling doesn't run from an app bundle, so it can't update itself.";
const NO_CARDS: &str = "Updates can't be asked about here.";
const BUSY: &str = "An update is already being installed.";

const NO_APPROVAL: &str = "This update wasn't approved.";
const PLAN: &str = "plan.json";
const LOCK: &str = ".download.lock";
const LOCK_STALE: Duration = Duration::from_secs(3600);

pub type Held = Arc<dyn Fn() -> Result<usize, String> + Send + Sync>;
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize)]
pub struct Running {
    pub pauses: Vec<String>,
    pub jobs: usize,
    pub shells: Vec<String>,
}

pub type Runs = Arc<dyn Fn() -> Running + Send + Sync>;
pub type Launch = Arc<dyn Fn(&Path) -> Result<(), String> + Send + Sync>;

pub struct UpdateOps {
    phase: Mutex<Phase>,
    updates: PathBuf,
    current: String,
    installed: Option<PathBuf>,
    downloads: Arc<dyn ReleaseDownloads>,
    unzip: Arc<dyn Unzip>,
    runner: Arc<dyn Runner>,
    held: Held,
    launch: Launch,
    consent: OnceLock<Weak<ConsentOps>>,
    runs: OnceLock<Runs>,
    app_pid: Mutex<Option<u32>>,
    token: Mutex<Option<(String, Option<String>)>>,
}

pub fn bundle_of(exe: &Path) -> Option<PathBuf> {
    exe.ancestors()
        .find(|p| p.extension().is_some_and(|e| e == "app"))
        .map(Path::to_path_buf)
}

pub fn lock_abandoned(owner: &str, age: Option<Duration>, alive: &dyn Fn(u32) -> bool) -> bool {
    if age.is_some_and(|age| age > LOCK_STALE) {
        return true;
    }
    owner
        .trim()
        .parse::<u32>()
        .ok()
        .is_some_and(|pid| !alive(pid))
}

pub fn take_lock(lock: &Path, me: u32, alive: &dyn Fn(u32) -> bool) -> Result<(), String> {
    if let Some(dir) = lock.parent() {
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    }
    let age = std::fs::metadata(lock)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| t.elapsed().ok());
    let owner = std::fs::read_to_string(lock).unwrap_or_default();
    if lock.exists() && lock_abandoned(&owner, age, alive) {
        let _ = std::fs::remove_file(lock);
    }
    let made = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(lock);
    let mut file = made.map_err(|_| "another download is already running".to_string())?;
    std::io::Write::write_all(&mut file, me.to_string().as_bytes()).map_err(|e| e.to_string())
}

pub fn pid_alive(pid: u32) -> bool {
    !matches!(crate::process_facts::process(pid), Process::Gone)
}

pub fn pending(states: impl IntoIterator<Item = State>) -> usize {
    let waiting = [
        State::Queued,
        State::Waiting,
        State::Sending,
        State::InQueue,
        State::Unsure,
    ];
    states.into_iter().filter(|s| waiting.contains(s)).count()
}

pub fn installable(bundle: Option<PathBuf>, dev: bool) -> Option<PathBuf> {
    bundle.filter(|b| !dev && b == Path::new(swap::INSTALLED))
}

pub fn outcome_of(file: &Path) -> Option<Result<String, String>> {
    let text = std::fs::read_to_string(file).ok()?;
    let value: Value = serde_json::from_str(&text).ok()?;
    let why = value["why"].as_str().unwrap_or_default().to_string();
    match value["result"].as_str()? {
        "installed" => Some(Ok(value["version"]
            .as_str()
            .unwrap_or_default()
            .to_string())),
        _ => Some(Err(why)),
    }
}

pub fn asides(installed: &Path) -> Vec<(String, PathBuf)> {
    let (Some(folder), Some(name)) = (installed.parent(), installed.file_name()) else {
        return Vec::new();
    };
    let prefix = format!(".{}.", name.to_string_lossy());
    let Ok(entries) = std::fs::read_dir(folder) else {
        return Vec::new();
    };
    let mut found: Vec<(String, PathBuf)> = entries
        .flatten()
        .filter_map(|e| {
            let file = e.file_name().to_string_lossy().into_owned();
            let rest = file.strip_prefix(&prefix)?;
            Some((rest.strip_suffix(".old")?.to_string(), e.path()))
        })
        .collect();
    let key = app_update::download::version_key;
    found.sort_by_key(|(v, _)| std::cmp::Reverse(key(v)));
    found
}

pub fn helper_busy(updates: &Path) -> bool {
    let Ok(entries) = std::fs::read_dir(updates) else {
        return false;
    };
    entries.flatten().any(|e| {
        let age = std::fs::metadata(e.path().join(PLAN))
            .and_then(|m| m.modified())
            .ok()
            .and_then(|t| t.elapsed().ok());
        let fresh = age.is_some_and(|age| age < LOCK_STALE);
        fresh && !e.path().join(update_helper::OUTCOME).exists()
    })
}

pub fn recover(installed: &Path, updates: &Path) {
    if helper_busy(updates) {
        return;
    }
    for (_, aside) in asides(installed) {
        if !installed.exists() {
            let _ = std::fs::rename(&aside, installed);
        } else if app_update::download::app_version(installed).is_some() {
            let _ = std::fs::remove_dir_all(&aside);
        }
    }
}

impl UpdateOps {
    pub fn for_daemon(data_dir: &Path, held: Held) -> Arc<UpdateOps> {
        let runner: Arc<dyn Runner> = Arc::new(ProcessRunner);
        let bundle = std::env::current_exe().ok().and_then(|exe| bundle_of(&exe));
        let installed = installable(bundle, cfg!(debug_assertions));
        if !cfg!(debug_assertions) {
            recover(
                Path::new(swap::INSTALLED),
                &app_update::updates_dir(data_dir),
            );
        }
        Arc::new(UpdateOps::new(
            app_update::updates_dir(data_dir),
            env!("CARGO_PKG_VERSION").to_string(),
            installed,
            Arc::new(CurlDownloads::new(runner.clone())),
            Arc::new(DittoUnzip::new(runner.clone())),
            runner,
            held,
            Arc::new(crate::update_helper::launch),
        ))
    }

    #[allow(clippy::too_many_arguments)]
    pub fn new(
        updates: PathBuf,
        current: String,
        installed: Option<PathBuf>,
        downloads: Arc<dyn ReleaseDownloads>,
        unzip: Arc<dyn Unzip>,
        runner: Arc<dyn Runner>,
        held: Held,
        launch: Launch,
    ) -> UpdateOps {
        let phase = match app_update::newest_ready(&updates) {
            Some((version, path)) if newer(&version, &current) => Phase::Ready { version, path },
            _ => Phase::Idle,
        };
        let phase = recovered(&updates).unwrap_or(phase);
        UpdateOps {
            phase: Mutex::new(phase),
            updates,
            current,
            installed,
            downloads,
            unzip,
            runner,
            held,
            launch,
            consent: OnceLock::new(),
            runs: OnceLock::new(),
            app_pid: Mutex::new(None),
            token: Mutex::new(None),
        }
    }

    fn redeem(&self, args: &Value) -> Result<Value, ApiError> {
        let given = args
            .get("token")
            .and_then(Value::as_str)
            .unwrap_or_default();
        let mut token = self
            .token
            .lock()
            .map_err(|_| ApiError::internal(NO_APPROVAL))?;
        let installing = matches!(self.phase(), Phase::Installing { .. });
        let matches = token
            .as_ref()
            .is_some_and(|(t, _)| !given.is_empty() && t == given);
        if !installing || !matches {
            return Err(ApiError::internal(NO_APPROVAL));
        }
        let team = token.take().and_then(|(_, team)| team);
        let mut reply = self.status();
        reply[update_helper::RELEASE_TEAM] = json!(team);
        Ok(reply)
    }

    fn watch(&self, plan: &Path) {
        let file = plan.with_file_name(crate::update_helper::OUTCOME);
        let deadline = Instant::now() + HELD_WAIT;
        while Instant::now() < deadline {
            match outcome_of(&file) {
                Some(Err(why)) => {
                    self.step(Event::InstallFailed { why });
                    return;
                }
                Some(Ok(_)) => return,
                None => std::thread::sleep(HELD_POLL),
            }
        }
        self.step(Event::InstallFailed {
            why: "the updater didn't finish".to_string(),
        });
    }

    pub fn set_consent(self: &Arc<Self>, consent: &Arc<ConsentOps>) {
        if self.consent.set(Arc::downgrade(consent)).is_ok() {
            consent.register(APP_UPDATE, Arc::new(Apply(Arc::downgrade(self))));
        }
    }

    pub fn set_runs(&self, runs: Runs) {
        let _ = self.runs.set(runs);
    }

    fn running(&self) -> Running {
        self.runs.get().map(|runs| runs()).unwrap_or_default()
    }

    fn facts(&self) -> Value {
        let running = self.running();
        let mut facts = vec![fact("consent-update-app-detail", json!({}))];
        if !running.pauses.is_empty() {
            let count = running.pauses.len();
            facts.push(fact("consent-update-app-pauses", json!({"count": count})));
        }
        if running.jobs > 0 {
            facts.push(fact(
                "consent-update-app-jobs",
                json!({"count": running.jobs}),
            ));
        }
        if !running.shells.is_empty() {
            let count = running.shells.len();
            facts.push(fact("consent-update-app-shells", json!({"count": count})));
        }
        json!(facts)
    }

    fn phase(&self) -> Phase {
        self.phase.lock().map(|p| p.clone()).unwrap_or(Phase::Idle)
    }

    pub fn saw(&self, caller: &Caller) {
        if caller.tier != Tier::App || caller.pid.is_none() {
            return;
        }
        if let Ok(mut pid) = self.app_pid.lock() {
            *pid = caller.pid;
        }
    }

    fn app_pid(&self) -> Option<u32> {
        self.app_pid.lock().ok().and_then(|p| *p)
    }

    fn step(&self, event: Event) -> Phase {
        let Ok(mut phase) = self.phase.lock() else {
            return Phase::Idle;
        };
        *phase = phase.step(event);
        phase.clone()
    }

    fn status(&self) -> Value {
        let phase = self.phase();
        json!({
            "current": self.current,
            "phase": phase,
            "held": (self.held)().ok(),
            "canInstall": self.installed.is_some(),
            "running": self.running(),
        })
    }

    fn check(&self) -> Result<Value, ApiError> {
        let found = feed::check(self.downloads.as_ref(), &self.updates, &self.current)
            .map_err(ApiError::internal)?;
        match found {
            Some(version) => self.step(Event::Found { version }),
            None => self.step(Event::UpToDate),
        };
        Ok(self.status())
    }

    fn download(self: &Arc<Self>, args: &Value) -> Result<Value, ApiError> {
        if matches!(self.phase(), Phase::Idle | Phase::Ready { .. }) {
            self.check()?;
        }
        let version = {
            let mut phase = self.phase.lock().map_err(|_| ApiError::internal(BUSY))?;
            let Some(version) = phase.wants_download(true).map(str::to_string) else {
                drop(phase);
                return Ok(self.status());
            };
            *phase = phase.step(Event::DownloadStarted);
            version
        };
        let wait = args.get("wait").and_then(Value::as_bool) == Some(true);
        let me = self.clone();
        let run = move || me.fetch(&version);
        if wait {
            run();
        } else {
            std::thread::spawn(run);
        }
        Ok(self.status())
    }

    fn fetch(&self, version: &str) {
        let lock = self.updates.join(LOCK);
        let got = take_lock(&lock, std::process::id(), &pid_alive).and_then(|_| {
            let got = app_update::download(
                self.downloads.as_ref(),
                self.unzip.as_ref(),
                &self.updates,
                version,
            );
            let _ = std::fs::remove_file(&lock);
            got
        });
        match got {
            Ok(path) => self.step(Event::Downloaded {
                version: version.to_string(),
                path,
            }),
            Err(why) => self.step(Event::DownloadFailed { why }),
        };
    }

    fn cards(&self) -> Result<Arc<ConsentOps>, ApiError> {
        self.consent
            .get()
            .and_then(Weak::upgrade)
            .ok_or_else(|| ApiError::internal(NO_CARDS))
    }

    fn ready(&self) -> Result<(String, PathBuf), ApiError> {
        match self.phase() {
            Phase::Ready { version, path } => return Ok((version, path)),
            Phase::Installing { .. } | Phase::Downloading { .. } => {
                return Err(ApiError::internal(BUSY))
            }
            _ => {}
        }
        match app_update::newest_ready(&self.updates) {
            Some((version, path)) if newer(&version, &self.current) => Ok((version, path)),
            _ => Err(ApiError::internal(NOTHING_READY)),
        }
    }

    fn install(self: &Arc<Self>, caller: &Caller, args: &Value) -> Result<Value, ApiError> {
        let (to, _) = self.ready()?;
        if self.installed.is_none() {
            return Err(ApiError::internal(NO_BUNDLE));
        }
        if caller.tier == Tier::App {
            return self.start(&to);
        }
        let consent = self.cards()?;
        let (reason, expires_in_ms, key) = options(args);
        let change = json!({"from": self.current, "to": to});
        let opening = Opening {
            parts: None,
            kind: APP_UPDATE,
            target: to.clone(),
            request: json!({"op": ops::UPDATE_INSTALL, "from": self.current, "to": to}),
            change,
            facts: self.facts(),
            reason,
            expires_in_ms,
            key,
            retry_of: retry_of(args),
        };
        if dry_run(args) {
            let would = consent.would(&opening)?;
            return Ok(
                json!({"dryRun": true, "op": ops::UPDATE_INSTALL, "would": "ask",
                "request": would, "error": null}),
            );
        }
        let opened = consent.open(caller, opening)?;
        Ok(shown(&consent, opened.row()))
    }

    fn start(self: &Arc<Self>, to: &str) -> Result<Value, ApiError> {
        let (ready, staged) = self.ready()?;
        if ready != to {
            return Err(ApiError::internal(NOTHING_READY));
        }
        let Some(installed) = self.installed.clone() else {
            return Err(ApiError::internal(NO_BUNDLE));
        };
        let token = random_token(32).map_err(|_| ApiError::internal(NO_APPROVAL))?;
        {
            let mut phase = self.phase.lock().map_err(|_| ApiError::internal(BUSY))?;
            if matches!(*phase, Phase::Installing { .. } | Phase::Downloading { .. }) {
                return Err(ApiError::internal(BUSY));
            }
            *phase = Phase::Installing {
                from: self.current.clone(),
                to: to.to_string(),
            };
        }
        if let Ok(mut slot) = self.token.lock() {
            *slot = None;
        }
        let held = (self.held)().ok();
        let me = self.clone();
        let to = to.to_string();
        std::thread::spawn(move || me.swap(&to, &installed, &staged, token));
        Ok(json!({"state": "installing", "held": held, "status": self.status()}))
    }

    fn quiet(&self) -> bool {
        matches!((self.held)().map(install_gate), Ok(Gate::Go))
    }

    fn swap(&self, to: &str, installed: &Path, staged: &Path, token: String) {
        let Ok(release) = app_update::download::verified_team(&self.updates, to) else {
            self.step(Event::InstallFailed {
                why: notchling_locale::update::release_unchecked().to_string(),
            });
            return;
        };
        let deadline = Instant::now() + HELD_WAIT;
        while !self.quiet() {
            if Instant::now() >= deadline {
                self.step(Event::InstallFailed {
                    why: "queued messages were still waiting to send".to_string(),
                });
                return;
            }
            std::thread::sleep(HELD_POLL);
        }
        let identity = self.identity(installed);
        let app = self.app_pid();
        let me = std::process::id();
        let runner = self.runner.as_ref();
        let app_started = app.and_then(|pid| update_helper::started_of(runner, pid));
        let me_started = update_helper::started_of(runner, me);
        let mut plan = swap::plan(&self.current, to, installed, staged, identity)
            .stopping(app, Some(me))
            .started(app_started, me_started)
            .released_by(release.clone());
        plan.token = token.clone();
        if let Ok(mut slot) = self.token.lock() {
            *slot = Some((token, release));
        }
        let file = self.updates.join(to).join(PLAN);
        let _ = std::fs::remove_file(file.with_file_name(crate::update_helper::OUTCOME));
        let written = serde_json::to_vec_pretty(&plan)
            .map_err(|e| e.to_string())
            .and_then(|bytes| std::fs::write(&file, bytes).map_err(|e| e.to_string()));
        match written.and_then(|_| (self.launch)(&file)) {
            Ok(()) => self.watch(&file),
            Err(why) => {
                self.step(Event::InstallFailed { why });
            }
        }
    }

    fn identity(&self, installed: &Path) -> Option<String> {
        let describe = self
            .runner
            .run(&Call::secs(sign::describe_argv(installed), SIGN_SECS));
        let listing = self
            .runner
            .run(&Call::secs(sign::identities_argv(), SIGN_SECS));
        let text = format!("{}\n{}", describe.out, describe.err);
        sign::pick(&text, &listing.out).map(|id| id.hash)
    }
}

fn recovered(updates: &Path) -> Option<Phase> {
    let mut found = None;
    for dir in std::fs::read_dir(updates).ok()?.flatten() {
        let outcome = dir.path().join(crate::update_helper::OUTCOME);
        let Some(result) = outcome_of(&outcome) else {
            continue;
        };
        let _ = std::fs::remove_file(&outcome);
        let _ = std::fs::remove_file(dir.path().join(PLAN));
        if let Err(why) = result {
            let version = dir.file_name().to_string_lossy().into_owned();
            let stage = Stage::Install;
            found = Some(Phase::Failed {
                version,
                stage,
                why,
            });
        }
    }
    found
}

pub fn newer(version: &str, current: &str) -> bool {
    app_update::download::version_key(version) > app_update::download::version_key(current)
}

struct Apply(Weak<UpdateOps>);

impl Handler for Apply {
    fn recheck(&self, row: &Consent) -> Result<(), String> {
        let ops = self.0.upgrade().ok_or_else(|| NO_CARDS.to_string())?;
        let to = row.change["to"].as_str().unwrap_or_default();
        match ops.ready() {
            Ok((ready, _)) if ready == to => Ok(()),
            Ok(_) => Err(NOTHING_READY.to_string()),
            Err(e) => Err(e.message),
        }
    }

    fn apply_failing(
        &self,
        row: &Consent,
        _by: Option<Answerer>,
        _device: Option<&str>,
    ) -> Result<Value, Failure> {
        let ops = self.0.upgrade().ok_or_else(Failure::unspoken)?;
        let to = row.change["to"].as_str().unwrap_or_default();
        ops.start(to).map_err(|e| Failure::of_api(&e))
    }
}

pub struct Shared(pub Arc<UpdateOps>);

impl OpGroup for Shared {
    fn spec(&self, op: &str) -> Option<OpSpec> {
        match op {
            ops::UPDATE_STATUS => Some(OpSpec::AGENT_READ),
            ops::UPDATE_CHECK | ops::UPDATE_DOWNLOAD | ops::UPDATE_INSTALL => {
                Some(OpSpec::AGENT_ACTS)
            }
            ops::UPDATE_REDEEM => Some(OpSpec::AGENT_ACTS),
            _ => None,
        }
    }

    fn call(&self, caller: &Caller, op: &str, args: &Value) -> Result<Value, ApiError> {
        self.0.saw(caller);
        match op {
            ops::UPDATE_STATUS => Ok(self.0.status()),
            ops::UPDATE_REDEEM => self.0.redeem(args),
            ops::UPDATE_CHECK => self.0.check(),
            ops::UPDATE_DOWNLOAD => self.0.download(args),
            ops::UPDATE_INSTALL => self.0.install(caller, args),
            other => Err(ApiError::internal(format!("{other} has no handler"))),
        }
    }
}

#[cfg(test)]
#[path = "ops_tests.rs"]
mod tests;
