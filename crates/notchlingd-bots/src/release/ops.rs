use crate::delivery_train::Notices;
use crate::inbox_ops::{InboxOps, Responder, Why};
use crate::op_group::OpGroup;
use crate::setup_cards::forbidden;
use crate::switches::SwitchFlag;
use notchling_engine::forge::permission::{Gate, Permission};
use notchling_engine::inbox::{Action, ActionId, Item, Kind, Source, State};
use notchling_local_api::{ops, ApiError, Caller, OpSpec, Tier};
use notchling_locale as t;
use notchling_work::delivery::release_config::Release;
use notchling_work::release::landed;
use notchling_work::release::smoke::{self, Build, Outcome, Record, Refusal};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::process::Command;
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, Weak};

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

pub const NAME: &str = "release";
pub const OFF: &str =
    "the release switch is off: no agent cuts or promotes a release until the user turns it on";
pub const NO_FEED: &str =
    "promotion to Stable needs the appcast feed: set NOTCHLING_RELEASE_FEED to its appcast.xml";
pub const SMOKE_SCRIPT: &str = "tools/release/smoke.sh";
pub const ID_PREFIX: &str = "release:cut:";
const SCRIPT: &str = "tools/release/release.py";

pub type Clock = Arc<dyn Fn() -> i64 + Send + Sync>;
pub type Cut = Arc<dyn Fn() -> bool + Send + Sync>;

pub type Configs = Arc<dyn Fn(&str) -> Option<Release> + Send + Sync>;

pub fn train_configs(train: Weak<crate::delivery_train::Train>) -> Configs {
    Arc::new(move |project: &str| {
        let repo = notchling_work::github::Repo::parse(project).ok()?;
        train
            .upgrade()?
            .config_text(&repo)
            .ok()
            .map(|(config, _)| config.release)
    })
}

pub trait Runner: Send + Sync {
    fn cut_beta(&self, release: &Release, version: &str) -> Result<String, String>;
    fn promote(&self, release: &Release, version: &str, beta: u32) -> Result<String, String>;
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SmokeRun {
    pub machine: String,
    pub cwd: String,
    pub bundle: String,
    pub version: String,
}

pub trait Smoker: Send + Sync {
    fn start(&self, caller: &Caller, run: &SmokeRun) -> Result<Value, ApiError>;
    fn job_exit(&self, caller: &Caller, job: &str) -> Option<i64>;
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Pending {
    version: String,
    machine: String,
    project: String,
    beta: Option<u32>,
}

pub trait Cards: Send + Sync {
    fn offer(&self, item: Item, cut: Cut);
}

pub fn release_feed() -> Option<PathBuf> {
    std::env::var_os("NOTCHLING_RELEASE_FEED")
        .map(PathBuf::from)
        .filter(|p| !p.as_os_str().is_empty())
}

pub struct ProcessRunner {
    feed: Option<PathBuf>,
}

pub const NO_RUNNER: &str =
    "the project's .notchling/delivery.json names no release.repo and release.python";

impl ProcessRunner {
    pub fn new(feed: Option<PathBuf>) -> ProcessRunner {
        ProcessRunner { feed }
    }

    fn run(&self, release: &Release, argv: Vec<String>) -> Result<String, String> {
        let (Some(repo), Some(python)) = (&release.repo, &release.python) else {
            return Err(NO_RUNNER.to_string());
        };
        let out = Command::new(python)
            .args(argv)
            .current_dir(repo)
            .output()
            .map_err(|e| format!("release.py can't start: {e}"))?;
        if out.status.success() {
            Ok(String::from_utf8_lossy(&out.stdout).trim().to_string())
        } else {
            Err(String::from_utf8_lossy(&out.stderr).trim().to_string())
        }
    }
}

pub fn stable_argv(version: &str, feed: &str, beta: u32) -> Vec<String> {
    let beta = beta.to_string();
    [
        SCRIPT,
        version,
        "--channel",
        "stable",
        "--feed",
        feed,
        "--beta",
        &beta,
    ]
    .iter()
    .map(|part| part.to_string())
    .collect()
}

fn quoted(text: &str) -> String {
    format!("'{}'", text.replace('\'', "'\\''"))
}

pub fn smoke_command(version: &str, bundle: &str) -> String {
    format!("sh {SMOKE_SCRIPT} {version} {}", quoted(bundle))
}

pub struct DispatchSmoker {
    dispatch: Arc<crate::cluster_dispatch::DispatchOps>,
    now: Clock,
}

impl DispatchSmoker {
    pub fn new(
        dispatch: Arc<crate::cluster_dispatch::DispatchOps>,
        now: Clock,
    ) -> Arc<DispatchSmoker> {
        Arc::new(DispatchSmoker { dispatch, now })
    }
}

pub fn exit_of(reply: &Value) -> Option<i64> {
    let job = reply.get("job").filter(|j| j.is_object()).unwrap_or(reply);
    (job.get("state").and_then(Value::as_str) == Some("done"))
        .then(|| job.get("exit").and_then(Value::as_i64))
        .flatten()
}

impl Smoker for DispatchSmoker {
    fn start(&self, caller: &Caller, run: &SmokeRun) -> Result<Value, ApiError> {
        let version = &run.version;
        let body = json!({
            "machine": run.machine,
            "tool": "shell",
            "cwd": run.cwd,
            "key": format!("smoke-{version}-{}", (self.now)()),
            "command": smoke_command(version, &run.bundle),
            "consent": {"reason": format!("Smoke run for Notchling {version}")},
        });
        self.dispatch.call(caller, ops::CLUSTER_DISPATCH, &body)
    }

    fn job_exit(&self, caller: &Caller, job: &str) -> Option<i64> {
        let reply = self
            .dispatch
            .call(caller, ops::JOBS_GET, &json!({"job": job}))
            .ok()?;
        exit_of(&reply)
    }
}

pub fn beta_argv(version: &str) -> Vec<String> {
    [SCRIPT, version, "--channel", "beta", "--push", "--open-pr"]
        .iter()
        .map(|part| part.to_string())
        .collect()
}

impl Runner for ProcessRunner {
    fn cut_beta(&self, release: &Release, version: &str) -> Result<String, String> {
        self.run(release, beta_argv(version))
    }

    fn promote(&self, release: &Release, version: &str, beta: u32) -> Result<String, String> {
        let feed = self.feed.as_ref().ok_or_else(|| NO_FEED.to_string())?;
        self.run(release, stable_argv(version, &feed.to_string_lossy(), beta))
    }
}

pub struct InboxCards {
    inbox: Arc<InboxOps>,
}

impl InboxCards {
    pub fn new(inbox: Arc<InboxOps>) -> Arc<InboxCards> {
        Arc::new(InboxCards { inbox })
    }
}

struct Click {
    cut: Cut,
    why: Why,
}

impl Responder for Click {
    fn answered(&self, _item: &Item, _action: ActionId) -> bool {
        false
    }

    fn answered_by(&self, _item: &Item, action: ActionId, by: &str) -> bool {
        if action != ActionId::Continue {
            return false;
        }
        if by != "mac" {
            return self.why.refuse(t::inbox::refused_mac_only());
        }
        self.why.done_or((self.cut)(), t::inbox::refused_release())
    }

    fn refusal_note(&self) -> Option<String> {
        self.why.take()
    }
}

impl Cards for InboxCards {
    fn offer(&self, item: Item, cut: Cut) {
        let click = Click {
            cut,
            why: Why::default(),
        };
        self.inbox.raise(item, Some(Arc::new(click)));
    }
}

pub fn card(id: String, title: String, detail: String, now: i64) -> Item {
    card_with(id, title, detail, now, t::delivery::release_cut())
}

pub fn card_with(id: String, title: String, detail: String, now: i64, label: &str) -> Item {
    Item {
        id,
        kind: Kind::Notice,
        title,
        detail,
        source: Source {
            node: None,
            session: None,
            job: None,
        },
        created_ms: now,
        expires_ms: None,
        actions: vec![
            Action {
                id: ActionId::Continue,
                label: label.to_string(),
                primary: true,
            },
            Action {
                id: ActionId::Done,
                label: t::inbox::decided_done().to_string(),
                primary: false,
            },
        ],
        state: State::Open,
        ..Default::default()
    }
}

pub struct ReleaseOps {
    me: Weak<ReleaseOps>,
    data_dir: PathBuf,
    switch: Arc<SwitchFlag>,
    runner: Arc<dyn Runner>,
    cards: Arc<dyn Cards>,
    smoker: Arc<dyn Smoker>,
    configs: Configs,
    pending: Mutex<BTreeMap<String, Pending>>,
    now: Clock,
    gate: OnceLock<std::sync::Weak<dyn Gate>>,
}

fn bad(text: &str, reason: &str) -> ApiError {
    ApiError::bad_request(text.to_string()).with_reason(reason)
}

fn text<'a>(args: &'a Value, key: &str) -> Option<&'a str> {
    args.get(key)
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
}

fn version_of(args: &Value) -> Result<String, ApiError> {
    let version = text(args, "version")
        .ok_or_else(|| bad("Say which version with --version, like 2.1.0.", "bad_value"))?;
    if !smoke::valid_version(version) {
        return Err(bad(
            &format!("{version} is not a version like 2.1.0."),
            "bad_value",
        ));
    }
    Ok(version.to_string())
}

fn project_of(args: &Value) -> Result<String, ApiError> {
    text(args, "project")
        .filter(|p| p.split('/').count() == 2 && !p.contains(char::is_whitespace))
        .map(str::to_string)
        .ok_or_else(|| bad("Say which project with --project owner/repo.", "bad_value"))
}

fn beta_of(args: &Value) -> Result<Option<u32>, ApiError> {
    match args.get("beta") {
        None | Some(Value::Null) => Ok(None),
        Some(v) => v
            .as_u64()
            .and_then(|n| u32::try_from(n).ok())
            .filter(|n| *n > 0)
            .map(Some)
            .ok_or_else(|| bad("--beta is the Beta build number, like 2.", "bad_value")),
    }
}

fn need_beta(args: &Value) -> Result<u32, ApiError> {
    beta_of(args)?.ok_or_else(|| {
        bad(
            "Say which Beta with --beta <N>, the N of vX.Y.Z-beta.N.",
            "bad_value",
        )
    })
}

pub struct Parts {
    pub runner: Arc<dyn Runner>,
    pub cards: Arc<dyn Cards>,
    pub smoker: Arc<dyn Smoker>,
    pub configs: Configs,
}

impl ReleaseOps {
    pub fn new(data_dir: PathBuf, parts: Parts, now: Clock) -> Arc<ReleaseOps> {
        Arc::new_cyclic(|me| ReleaseOps {
            me: me.clone(),
            data_dir,
            switch: SwitchFlag::off(NAME, OFF),
            runner: parts.runner,
            cards: parts.cards,
            smoker: parts.smoker,
            configs: parts.configs,
            pending: Mutex::new(BTreeMap::new()),
            now,
            gate: OnceLock::new(),
        })
    }

    pub fn link_gate(&self, gate: Arc<dyn Gate>) {
        let _ = self.gate.set(Arc::downgrade(&gate));
    }

    fn permitted(&self, project: &str) -> bool {
        self.gate
            .get()
            .and_then(|gate| gate.upgrade())
            .is_none_or(|gate| gate.allows(project, Permission::Release))
    }

    fn release_of(&self, project: &str) -> Result<Release, ApiError> {
        (self.configs)(project).ok_or_else(|| {
            bad(
                &format!("{project} has no readable .notchling/delivery.json."),
                "no_config",
            )
        })
    }

    pub fn switch(&self) -> &Arc<SwitchFlag> {
        &self.switch
    }

    fn cutter(&self, project: &str, version: &str) -> Cut {
        let me = self.me.clone();
        let project = project.to_string();
        let version = version.to_string();
        Arc::new(move || {
            me.upgrade().is_some_and(|ops| {
                ops.switch.is_on()
                    && ops.permitted(&project)
                    && (ops.configs)(&project)
                        .is_some_and(|release| ops.runner.cut_beta(&release, &version).is_ok())
            })
        })
    }

    fn offer(&self, project: &str, version: &str, title: String, detail: String) -> String {
        let id = format!("{ID_PREFIX}{project}:{version}");
        let item = card(id.clone(), title, detail, (self.now)());
        self.cards.offer(item, self.cutter(project, version));
        id
    }

    pub fn smoke_recorded(&self, record: &Record) -> bool {
        if record.build != Build::Main || record.result != Outcome::Pass || !self.switch.is_on() {
            return false;
        }
        let Some(project) = record.project.as_deref() else {
            return false;
        };
        if !matches!(landed::take(&self.data_dir, project), Ok(Some(_))) {
            return false;
        }
        self.offer(
            project,
            &record.version,
            t::delivery::release_offer_title(&record.version, project),
            t::delivery::release_offer_detail(&record.machine),
        );
        true
    }

    fn record(&self, caller: &Caller, args: &Value) -> Result<Value, ApiError> {
        let version = version_of(args)?;
        let result = text(args, "result")
            .and_then(Outcome::parse)
            .ok_or_else(|| bad("--result is pass or fail.", "bad_value"))?;
        let bound = if caller.tier != Tier::App && result == Outcome::Pass {
            Some(self.bound_pass(caller, args, &version)?)
        } else {
            None
        };
        let machine = text(args, "machine")
            .filter(|m| smoke::valid_machine(m))
            .ok_or_else(|| {
                bad(
                    "Say which machine ran it with --machine <name>.",
                    "bad_value",
                )
            })?;
        let build = match text(args, "build") {
            Some(word) => {
                Build::parse(word).ok_or_else(|| bad("--build is beta or main.", "bad_value"))?
            }
            None => Build::Beta,
        };
        let project = match text(args, "project") {
            Some(_) => Some(project_of(args)?),
            None => None,
        };
        let mut row = Record {
            version,
            result,
            machine: machine.to_string(),
            build,
            project,
            beta: beta_of(args)?,
            job: None,
            at: ((self.now)() / 1000) as u64,
        };
        if let Some((job, pending)) = bound {
            row.machine = pending.machine;
            row.project = Some(pending.project);
            row.beta = pending.beta;
            row.build = if pending.beta.is_some() {
                Build::Beta
            } else {
                Build::Main
            };
            row.job = Some(job);
        }
        let kept = smoke::record(&self.data_dir, row).map_err(ApiError::internal)?;
        let offered = self.smoke_recorded(&kept);
        Ok(json!({"recorded": kept, "offered": offered}))
    }

    fn bound_pass(
        &self,
        caller: &Caller,
        args: &Value,
        version: &str,
    ) -> Result<(String, Pending), ApiError> {
        let refuse = || forbidden(t::delivery::release_pass_needs_person(), "needs_person");
        let job = text(args, "job").ok_or_else(refuse)?;
        let pending = lock(&self.pending).get(job).cloned().ok_or_else(refuse)?;
        if pending.version != version || self.smoker.job_exit(caller, job) != Some(0) {
            return Err(refuse());
        }
        lock(&self.pending).remove(job);
        Ok((job.to_string(), pending))
    }

    fn status(&self, args: &Value) -> Result<Value, ApiError> {
        let version = match text(args, "version") {
            Some(_) => Some(version_of(args)?),
            None => None,
        };
        let records =
            smoke::list(&self.data_dir, version.as_deref()).map_err(ApiError::internal)?;
        let mut reply = json!({"switchOn": self.switch.is_on(), "records": records});
        if let (Some(version), Some(beta)) = (version, beta_of(args)?) {
            match smoke::promotion(&self.data_dir, &version, beta) {
                Ok(_) => reply["canPromote"] = json!(true),
                Err(why) => {
                    reply["canPromote"] = json!(false);
                    reply["why"] = json!(why.reason());
                }
            }
        }
        Ok(reply)
    }

    fn smoke_run(&self, caller: &Caller, args: &Value) -> Result<Value, ApiError> {
        let version = version_of(args)?;
        let project = project_of(args)?;
        let beta = beta_of(args)?;
        let release = self.release_of(&project)?;
        let machine = match text(args, "machine") {
            Some(name) if smoke::valid_machine(name) => name.to_string(),
            Some(_) => return Err(bad("That is not a machine name.", "bad_value")),
            None => release.smoke_machine.clone().ok_or_else(|| {
                bad(
                    "Say which machine with --machine, or set release.smokeMachine.",
                    "bad_value",
                )
            })?,
        };
        let (Some(bundle), Some(cwd)) =
            (release.bundle_on(&machine), release.checkout_on(&machine))
        else {
            return Err(bad(
                &format!("release.bundles and release.checkouts name no path on {machine}."),
                "no_path",
            ));
        };
        let run = SmokeRun {
            machine: machine.clone(),
            cwd: cwd.to_string(),
            bundle: bundle.to_string(),
            version: version.clone(),
        };
        let reply = self.smoker.start(caller, &run)?;
        if let Some(job) = reply.get("job").and_then(Value::as_str) {
            lock(&self.pending).insert(
                job.to_string(),
                Pending {
                    version,
                    machine,
                    project,
                    beta,
                },
            );
        }
        Ok(reply)
    }

    fn need_switch(&self, project: &str) -> Result<(), ApiError> {
        if !self.switch.is_on() {
            return Err(forbidden(OFF, "switch_off"));
        }
        if !self.permitted(project) {
            return Err(forbidden(
                &Permission::Release.refusal(project),
                "switch_off",
            ));
        }
        Ok(())
    }

    fn cut(&self, args: &Value) -> Result<Value, ApiError> {
        let version = version_of(args)?;
        let project = project_of(args)?;
        self.need_switch(&project)?;
        self.release_of(&project)?;
        let id = self.offer(
            &project,
            &version,
            t::delivery::release_ask_title(&version, &project),
            t::delivery::release_ask_detail().to_string(),
        );
        Ok(json!({"asked": true, "id": id, "version": version, "project": project}))
    }

    fn promoter(&self, project: &str, version: &str, beta: u32) -> Cut {
        let me = self.me.clone();
        let project = project.to_string();
        let version = version.to_string();
        Arc::new(move || {
            me.upgrade().is_some_and(|ops| {
                ops.switch.is_on()
                    && ops.permitted(&project)
                    && smoke::promotion(&ops.data_dir, &version, beta).is_ok()
                    && (ops.configs)(&project)
                        .is_some_and(|release| ops.runner.promote(&release, &version, beta).is_ok())
            })
        })
    }

    fn promote(&self, caller: &Caller, args: &Value) -> Result<Value, ApiError> {
        let version = version_of(args)?;
        let project = project_of(args)?;
        let beta = need_beta(args)?;
        self.need_switch(&project)?;
        let release = self.release_of(&project)?;
        if caller.tier != Tier::App {
            smoke::promotion(&self.data_dir, &version, beta)
                .map_err(|why| forbidden(why.reason(), why.reason()))?;
            let id = format!("{ID_PREFIX}promote:{project}:{version}:beta.{beta}");
            let item = card_with(
                id.clone(),
                t::delivery::release_promote_title(&version),
                t::delivery::release_promote_detail().to_string(),
                (self.now)(),
                t::delivery::release_promote(),
            );
            self.cards
                .offer(item, self.promoter(&project, &version, beta));
            return Ok(json!({"asked": true, "id": id, "version": version, "beta": beta}));
        }
        let proof = smoke::promotion(&self.data_dir, &version, beta).map_err(|why| {
            let words = match &why {
                Refusal::NoRecord => format!(
                    "No passing smoke record for {version} on the Beta build. Run the smoke run on the Beta first."
                ),
                Refusal::Failed(machine) => {
                    format!("The smoke run for {version} on the Beta build failed on {machine}.")
                }
            };
            forbidden(&words, why.reason())
        })?;
        let said = self
            .runner
            .promote(&release, &version, beta)
            .map_err(ApiError::internal)?;
        Ok(json!({"promoted": true, "version": version, "smoke": proof, "output": said}))
    }

    fn off(&self) -> Value {
        let changed = self.switch.set(false);
        json!({"on": false, "changed": changed})
    }

    fn on(&self) -> Value {
        self.switch.set(true);
        json!({"on": true})
    }
}

impl Notices for ReleaseOps {
    fn landed(&self, project: &str, _prs: &[u64], sha: &str) {
        let _ = landed::mark(&self.data_dir, project, sha);
    }

    fn ejected(&self, _project: &str, _pr: u64, _reason: &str) {}

    fn held(&self, _project: &str, _reason: &str) {}
}

pub struct Fan(pub Vec<Arc<dyn Notices>>);

impl Notices for Fan {
    fn landed(&self, project: &str, prs: &[u64], sha: &str) {
        self.0.iter().for_each(|n| n.landed(project, prs, sha));
    }

    fn ejected(&self, project: &str, pr: u64, reason: &str) {
        self.0.iter().for_each(|n| n.ejected(project, pr, reason));
    }

    fn held(&self, project: &str, reason: &str) {
        self.0.iter().for_each(|n| n.held(project, reason));
    }

    fn broken(&self, project: &str, reason: &str, lowered: bool) {
        self.0
            .iter()
            .for_each(|n| n.broken(project, reason, lowered));
    }

    fn reverted(&self, project: &str, pr: u64, prs: &[u64], sha: &str) {
        self.0
            .iter()
            .for_each(|n| n.reverted(project, pr, prs, sha));
    }
}

impl OpGroup for ReleaseOps {
    fn spec(&self, op: &str) -> Option<OpSpec> {
        match op {
            ops::RELEASE_SMOKE_STATUS => Some(OpSpec::AGENT_READ),
            ops::RELEASE_CUT
            | ops::RELEASE_PROMOTE
            | ops::RELEASE_SMOKE_RECORD
            | ops::RELEASE_SMOKE_RUN
            | ops::RELEASE_SWITCH_OFF => Some(OpSpec::AGENT_ACTS),
            ops::RELEASE_SWITCH_ON => Some(OpSpec::APP),
            _ => None,
        }
    }

    fn call(&self, caller: &Caller, op: &str, args: &Value) -> Result<Value, ApiError> {
        match op {
            ops::RELEASE_SMOKE_RECORD => self.record(caller, args),
            ops::RELEASE_SMOKE_RUN => self.smoke_run(caller, args),
            ops::RELEASE_SMOKE_STATUS => self.status(args),
            ops::RELEASE_CUT => self.cut(args),
            ops::RELEASE_PROMOTE => self.promote(caller, args),
            ops::RELEASE_SWITCH_OFF => Ok(self.off()),
            ops::RELEASE_SWITCH_ON => Ok(self.on()),
            other => Err(ApiError::internal(format!("{other} has no handler"))),
        }
    }
}
