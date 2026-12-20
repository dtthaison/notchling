use crate::delivery_train::Notices;
use crate::inbox_ops::{InboxOps, Responder};
use crate::op_group::OpGroup;
use crate::setup_cards::forbidden;
use crate::switches::SwitchFlag;
use notchling_engine::inbox::{Action, ActionId, Item, Kind, Source, State};
use notchling_engine::release::landed;
use notchling_engine::release::smoke::{self, Build, Outcome, Record, Refusal};
use notchling_local_api::{ops, ApiError, Caller, OpSpec, Tier};
use notchling_locale as t;
use serde_json::{json, Value};
use std::path::PathBuf;
use std::process::Command;
use std::sync::{Arc, Weak};

pub const NAME: &str = "release";
pub const OFF: &str =
    "the release switch is off: no agent cuts or promotes a release until the user turns it on";
pub const NO_FEED: &str =
    "promotion to Stable needs the appcast feed: set NOTCHLING_RELEASE_FEED to its appcast.xml";
pub const SMOKE_SCRIPT: &str = "tools/release/smoke.sh";
pub const SMOKE_MACHINE: &str = "m1";
pub const ID_PREFIX: &str = "release:cut:";
const SCRIPT: &str = "tools/release/release.py";

pub type Clock = Arc<dyn Fn() -> i64 + Send + Sync>;
pub type Cut = Arc<dyn Fn() -> bool + Send + Sync>;

pub trait Runner: Send + Sync {
    fn cut_beta(&self, version: &str) -> Result<String, String>;
    fn promote(&self, version: &str) -> Result<String, String>;
}

pub trait Smoker: Send + Sync {
    fn start(&self, caller: &Caller, machine: &str, version: &str) -> Result<Value, ApiError>;
}

pub trait Cards: Send + Sync {
    fn offer(&self, item: Item, cut: Cut);
}

pub fn release_root() -> PathBuf {
    std::env::var_os("NOTCHLING_RELEASE_REPO")
        .map(PathBuf::from)
        .or_else(|| std::env::current_dir().ok())
        .unwrap_or_default()
}

pub fn release_feed() -> Option<PathBuf> {
    std::env::var_os("NOTCHLING_RELEASE_FEED")
        .map(PathBuf::from)
        .filter(|p| !p.as_os_str().is_empty())
}

pub struct ProcessRunner {
    root: PathBuf,
    feed: Option<PathBuf>,
}

impl ProcessRunner {
    pub fn new(root: PathBuf, feed: Option<PathBuf>) -> ProcessRunner {
        ProcessRunner { root, feed }
    }

    fn run(&self, argv: Vec<String>) -> Result<String, String> {
        let out = Command::new("python3")
            .args(argv)
            .current_dir(&self.root)
            .output()
            .map_err(|e| format!("release.py can't start: {e}"))?;
        if out.status.success() {
            Ok(String::from_utf8_lossy(&out.stdout).trim().to_string())
        } else {
            Err(String::from_utf8_lossy(&out.stderr).trim().to_string())
        }
    }
}

pub fn stable_argv(version: &str, feed: &str) -> Vec<String> {
    [SCRIPT, version, "--channel", "stable", "--feed", feed]
        .iter()
        .map(|part| part.to_string())
        .collect()
}

pub fn smoke_command(version: &str) -> String {
    format!("sh {SMOKE_SCRIPT} {version}")
}

pub struct DispatchSmoker {
    dispatch: Arc<crate::cluster_dispatch::DispatchOps>,
    root: PathBuf,
    now: Clock,
}

impl DispatchSmoker {
    pub fn new(
        dispatch: Arc<crate::cluster_dispatch::DispatchOps>,
        root: PathBuf,
        now: Clock,
    ) -> Arc<DispatchSmoker> {
        Arc::new(DispatchSmoker {
            dispatch,
            root,
            now,
        })
    }
}

impl Smoker for DispatchSmoker {
    fn start(&self, caller: &Caller, machine: &str, version: &str) -> Result<Value, ApiError> {
        let body = json!({
            "machine": machine,
            "tool": "shell",
            "cwd": self.root.to_string_lossy(),
            "key": format!("smoke-{version}-{}", (self.now)()),
            "command": smoke_command(version),
            "consent": {"reason": format!("Smoke run for Notchling {version}")},
        });
        self.dispatch.call(caller, ops::CLUSTER_DISPATCH, &body)
    }
}

pub fn beta_argv(version: &str) -> Vec<String> {
    [SCRIPT, version, "--channel", "beta", "--push", "--open-pr"]
        .iter()
        .map(|part| part.to_string())
        .collect()
}

impl Runner for ProcessRunner {
    fn cut_beta(&self, version: &str) -> Result<String, String> {
        self.run(beta_argv(version))
    }

    fn promote(&self, version: &str) -> Result<String, String> {
        let feed = self.feed.as_ref().ok_or_else(|| NO_FEED.to_string())?;
        self.run(stable_argv(version, &feed.to_string_lossy()))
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

struct Click(Cut);

impl Responder for Click {
    fn answered(&self, _item: &Item, _action: ActionId) -> bool {
        false
    }

    fn answered_by(&self, _item: &Item, action: ActionId, by: &str) -> bool {
        action == ActionId::Continue && by == "mac" && (self.0)()
    }
}

impl Cards for InboxCards {
    fn offer(&self, item: Item, cut: Cut) {
        self.inbox.raise(item, Some(Arc::new(Click(cut))));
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
    now: Clock,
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

impl ReleaseOps {
    pub fn new(
        data_dir: PathBuf,
        runner: Arc<dyn Runner>,
        cards: Arc<dyn Cards>,
        smoker: Arc<dyn Smoker>,
        now: Clock,
    ) -> Arc<ReleaseOps> {
        Arc::new_cyclic(|me| ReleaseOps {
            me: me.clone(),
            data_dir,
            switch: SwitchFlag::off(NAME, OFF),
            runner,
            cards,
            smoker,
            now,
        })
    }

    pub fn switch(&self) -> &Arc<SwitchFlag> {
        &self.switch
    }

    fn cutter(&self, version: &str) -> Cut {
        let me = self.me.clone();
        let version = version.to_string();
        Arc::new(move || {
            me.upgrade()
                .is_some_and(|ops| ops.switch.is_on() && ops.runner.cut_beta(&version).is_ok())
        })
    }

    fn offer(&self, project: &str, version: &str, title: String, detail: String) -> String {
        let id = format!("{ID_PREFIX}{project}:{version}");
        let item = card(id.clone(), title, detail, (self.now)());
        self.cards.offer(item, self.cutter(version));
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
        if result == Outcome::Pass && caller.tier != Tier::App {
            return Err(forbidden(
                t::delivery::release_pass_needs_person(),
                "needs_person",
            ));
        }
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
        let kept = smoke::record(
            &self.data_dir,
            Record {
                version,
                result,
                machine: machine.to_string(),
                build,
                project,
                at: ((self.now)() / 1000) as u64,
            },
        )
        .map_err(ApiError::internal)?;
        let offered = self.smoke_recorded(&kept);
        Ok(json!({"recorded": kept, "offered": offered}))
    }

    fn status(&self, args: &Value) -> Result<Value, ApiError> {
        let version = match text(args, "version") {
            Some(_) => Some(version_of(args)?),
            None => None,
        };
        let records =
            smoke::list(&self.data_dir, version.as_deref()).map_err(ApiError::internal)?;
        let mut reply = json!({"switchOn": self.switch.is_on(), "records": records});
        if let Some(version) = version {
            match smoke::promotion(&self.data_dir, &version) {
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
        let machine = match text(args, "machine") {
            Some(name) if smoke::valid_machine(name) => name.to_string(),
            Some(_) => return Err(bad("That is not a machine name.", "bad_value")),
            None => SMOKE_MACHINE.to_string(),
        };
        self.smoker.start(caller, &machine, &version)
    }

    fn need_switch(&self) -> Result<(), ApiError> {
        if self.switch.is_on() {
            Ok(())
        } else {
            Err(forbidden(OFF, "switch_off"))
        }
    }

    fn cut(&self, args: &Value) -> Result<Value, ApiError> {
        let version = version_of(args)?;
        let project = project_of(args)?;
        self.need_switch()?;
        let id = self.offer(
            &project,
            &version,
            t::delivery::release_ask_title(&version, &project),
            t::delivery::release_ask_detail().to_string(),
        );
        Ok(json!({"asked": true, "id": id, "version": version, "project": project}))
    }

    fn promoter(&self, version: &str) -> Cut {
        let me = self.me.clone();
        let version = version.to_string();
        Arc::new(move || {
            me.upgrade().is_some_and(|ops| {
                ops.switch.is_on()
                    && smoke::promotion(&ops.data_dir, &version).is_ok()
                    && ops.runner.promote(&version).is_ok()
            })
        })
    }

    fn promote(&self, caller: &Caller, args: &Value) -> Result<Value, ApiError> {
        let version = version_of(args)?;
        self.need_switch()?;
        if caller.tier != Tier::App {
            smoke::promotion(&self.data_dir, &version)
                .map_err(|why| forbidden(why.reason(), why.reason()))?;
            let id = format!("{ID_PREFIX}promote:{version}");
            let item = card_with(
                id.clone(),
                t::delivery::release_promote_title(&version),
                t::delivery::release_promote_detail().to_string(),
                (self.now)(),
                t::delivery::release_promote(),
            );
            self.cards.offer(item, self.promoter(&version));
            return Ok(json!({"asked": true, "id": id, "version": version}));
        }
        let proof = smoke::promotion(&self.data_dir, &version).map_err(|why| {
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
        let said = self.runner.promote(&version).map_err(ApiError::internal)?;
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
