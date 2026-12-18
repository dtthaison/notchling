use crate::consent_failure::Failure;
use crate::consent_ops::{options, retry_of, ConsentOps, Handler, Opening};
use crate::op_group::OpGroup;
use crate::setup_cards::{dry_run, fact, shown};
use notchling_engine::app_update::{
    self, feed, install_gate, sign, swap, DittoUnzip, Event, Gate, Phase, Unzip,
};
use notchling_engine::consent::{Consent, APP_UPDATE};
use notchling_engine::machines::process::ProcessRunner;
use notchling_engine::machines::release_download::{CurlDownloads, ReleaseDownloads};
use notchling_engine::machines::runner::{Call, Runner};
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

pub type Held = Arc<dyn Fn() -> usize + Send + Sync>;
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
    app_pid: Mutex<Option<u32>>,
}

pub fn bundle_of(exe: &Path) -> Option<PathBuf> {
    exe.ancestors()
        .find(|p| p.extension().is_some_and(|e| e == "app"))
        .map(Path::to_path_buf)
}

impl UpdateOps {
    pub fn for_daemon(data_dir: &Path, held: Held) -> Arc<UpdateOps> {
        let runner: Arc<dyn Runner> = Arc::new(ProcessRunner);
        let installed = std::env::current_exe().ok().and_then(|exe| bundle_of(&exe));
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
            app_pid: Mutex::new(None),
        }
    }

    pub fn set_consent(self: &Arc<Self>, consent: &Arc<ConsentOps>) {
        if self.consent.set(Arc::downgrade(consent)).is_ok() {
            consent.register(APP_UPDATE, Arc::new(Apply(Arc::downgrade(self))));
        }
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
            "held": (self.held)(),
            "canInstall": self.installed.is_some(),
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
        if matches!(self.phase(), Phase::Idle) {
            self.check()?;
        }
        let phase = self.phase();
        let Some(version) = phase.wants_download(true).map(str::to_string) else {
            return Ok(self.status());
        };
        self.step(Event::DownloadStarted);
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
        let got = app_update::download(
            self.downloads.as_ref(),
            self.unzip.as_ref(),
            &self.updates,
            version,
        );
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
            facts: json!([fact("consent-update-app-detail", json!({}))]),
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
        let held = (self.held)();
        self.step(Event::InstallStarted {
            from: self.current.clone(),
        });
        let me = self.clone();
        let to = to.to_string();
        std::thread::spawn(move || me.swap(&to, &installed, &staged));
        let gate = install_gate(held);
        let waiting = match gate {
            Gate::Go => 0,
            Gate::WaitForHeld(n) => n,
        };
        Ok(json!({"state": "installing", "held": waiting, "status": self.status()}))
    }

    fn swap(&self, to: &str, installed: &Path, staged: &Path) {
        let deadline = Instant::now() + HELD_WAIT;
        while install_gate((self.held)()) != Gate::Go {
            if Instant::now() >= deadline {
                self.step(Event::InstallFailed {
                    why: "queued messages were still waiting to send".to_string(),
                });
                return;
            }
            std::thread::sleep(HELD_POLL);
        }
        let identity = self.identity(installed);
        let plan = swap::plan(&self.current, to, installed, staged, identity)
            .stopping(self.app_pid(), Some(std::process::id()));
        let file = self.updates.join(to).join("plan.json");
        let written = serde_json::to_vec_pretty(&plan)
            .map_err(|e| e.to_string())
            .and_then(|bytes| std::fs::write(&file, bytes).map_err(|e| e.to_string()));
        if let Err(why) = written.and_then(|_| (self.launch)(&file)) {
            self.step(Event::InstallFailed { why });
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
            _ => None,
        }
    }

    fn call(&self, caller: &Caller, op: &str, args: &Value) -> Result<Value, ApiError> {
        self.0.saw(caller);
        match op {
            ops::UPDATE_STATUS => Ok(self.0.status()),
            ops::UPDATE_CHECK => self.0.check(),
            ops::UPDATE_DOWNLOAD => self.0.download(args),
            ops::UPDATE_INSTALL => self.0.install(caller, args),
            other => Err(ApiError::internal(format!("{other} has no handler"))),
        }
    }
}

#[cfg(test)]
#[path = "update_ops_tests.rs"]
mod tests;
