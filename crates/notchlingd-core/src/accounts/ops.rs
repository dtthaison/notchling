use crate::accounts_late::{self, ticket_arg, Tickets, REPLY_WAIT, RESULT_WAIT};
use crate::accounts_login::Logins;
use crate::accounts_signin::{Added, Outcome, Refused, SignIns, OTHER_ACCOUNT};
use crate::acting::ACTING_OFF;
use crate::acting_ops::{bad, forbidden, text_arg, ActingOps, Room, EXIT_WAIT};
use crate::layout::Layout;
use crate::op_group::OpGroup;
use crate::switches::{SwitchFlag, ACCOUNTS_OFF};
use notchling_engine::accounts::claude::{
    account_value, AccountError, ClaudeAccounts, ClaudeEnv, LaneSwap, LoginSeat, SignInError,
    Snapshot, SwitchWhy,
};
use notchling_engine::accounts::http::{
    HttpClient, HttpRequest, HttpResponse, LiveHttp, NoNetwork,
};
use notchling_engine::accounts::keychain::{
    KeychainError, Keys, NoKeychain, SecurityOutput, SecurityRunner, SystemSecurity,
};
use notchling_engine::control::{plan_move_all_jobs, ControlError, JobMove, MoveAllPlan};
use notchling_engine::cost::account_log::{AccountSwitches, NoSwitches};
use notchling_engine::lanes::{start_command, LaneStore, Turn};
use notchling_events::{Emit, NoEmit};
use notchling_local_api::{ops, topics, ApiError, Caller, ErrorCode, OpSpec, Tier};
use notchling_locale::accounts as words;
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::Duration;

pub const ACCOUNT_OPS: [&str; 11] = [
    ops::ACCOUNTS_LIST,
    ops::ACCOUNTS_SWITCH,
    ops::ACCOUNTS_ADD_BEGIN,
    ops::ACCOUNTS_ADD_FINISH,
    ops::ACCOUNTS_REMOVE,
    ops::ACCOUNTS_MOVE_ALL,
    ops::ACCOUNTS_RESULT,
    ops::LANES_LIST,
    ops::LANES_CREATE,
    ops::LANES_REMOVE,
    ops::LANES_SWITCH,
];

pub const FINISH_WAIT: Duration = Duration::from_millis(4000);

pub struct GatedSecurity {
    pub flag: Arc<SwitchFlag>,
    pub inner: Arc<dyn SecurityRunner>,
}

impl SecurityRunner for GatedSecurity {
    fn run(&self, args: &[String], stdin: Option<&[u8]>) -> Result<SecurityOutput, KeychainError> {
        if !self.flag.is_on() {
            return Err(KeychainError::Unsupported(ACCOUNTS_OFF.into()));
        }
        self.inner.run(args, stdin)
    }
}

pub struct GatedHttp {
    pub flag: Arc<SwitchFlag>,
    pub inner: Arc<dyn HttpClient>,
}

impl HttpClient for GatedHttp {
    fn send(&self, request: &HttpRequest) -> HttpResponse {
        if !self.flag.is_on() {
            return HttpResponse {
                status: 0,
                body: Vec::new(),
            };
        }
        self.inner.send(request)
    }
}

pub type Random = Arc<dyn Fn() -> Option<[u8; 64]> + Send + Sync>;

#[derive(Clone)]
struct Ctx {
    flag: Arc<SwitchFlag>,
    store: Arc<ClaudeAccounts>,
    room: Arc<dyn Room>,
    acting: Arc<OnceLock<Arc<ActingOps>>>,
    codex_lanes: Arc<OnceLock<(Arc<crate::codex_ops::StoreLanes>, std::path::PathBuf)>>,
    logins: Arc<OnceLock<Arc<Logins>>>,
}

pub struct AccountsOps {
    ctx: Ctx,
    signins: Arc<SignIns>,
    again: Arc<SignIns>,
    random: Random,
    tickets: Arc<Tickets>,
    reply_wait_ms: AtomicU64,
}

impl AccountsOps {
    pub fn new(
        flag: Arc<SwitchFlag>,
        store: Arc<ClaudeAccounts>,
        room: Arc<dyn Room>,
        random: Random,
    ) -> AccountsOps {
        let signins = Arc::new(SignIns::default());
        let again = Arc::new(SignIns::default());
        let off = [signins.clone(), again.clone()];
        flag.subscribe(move |on| {
            if !on {
                off.iter().for_each(|s| s.cancel_all());
            }
        });
        store.tell_processes_by(crate::process_facts::process);
        AccountsOps {
            ctx: Ctx {
                flag,
                store,
                room,
                acting: Arc::new(OnceLock::new()),
                codex_lanes: Arc::new(OnceLock::new()),
                logins: Arc::new(OnceLock::new()),
            },
            signins,
            again,
            random,
            tickets: Arc::new(Tickets::default()),
            reply_wait_ms: AtomicU64::new(REPLY_WAIT.as_millis() as u64),
        }
    }

    pub fn for_daemon(layout: &Layout, flag: Arc<SwitchFlag>, room: Arc<dyn Room>) -> AccountsOps {
        AccountsOps::recording(layout, flag, room, Arc::new(NoEmit), Arc::new(NoSwitches))
    }

    pub fn recording(
        layout: &Layout,
        flag: Arc<SwitchFlag>,
        room: Arc<dyn Room>,
        events: Arc<dyn Emit>,
        history: Arc<dyn AccountSwitches>,
    ) -> AccountsOps {
        let (runner, http): (Arc<dyn SecurityRunner>, Arc<dyn HttpClient>) = if layout.fixture {
            (
                Arc::new(NoKeychain("a fixture root reaches no Keychain")),
                Arc::new(NoNetwork),
            )
        } else {
            (Arc::new(SystemSecurity), Arc::new(LiveHttp))
        };
        let home = layout.home();
        let env = ClaudeEnv {
            keys: Keys {
                runner: Arc::new(GatedSecurity {
                    flag: flag.clone(),
                    inner: runner.clone(),
                }),
                user: user_name(),
            },
            undo_keys: Keys {
                runner,
                user: user_name(),
            },
            http: Arc::new(GatedHttp {
                flag: flag.clone(),
                inner: http,
            }),
            now_ms: Arc::new(crate::acting_ops::now_ms),
            config_file: home.join(".claude.json"),
            data_dir: layout.data_dir.clone(),
            list_file: layout.data_dir.join("daemon").join("accounts.json"),
            lanes: LaneStore::new(&home, &layout.data_dir),
            events,
            history,
        };
        AccountsOps::new(
            flag,
            Arc::new(ClaudeAccounts::new(env)),
            room,
            Arc::new(notchling_engine::accounts::claude::signin::random_seed),
        )
    }

    pub fn attach_acting(&self, acting: Arc<ActingOps>) {
        let _ = self.ctx.acting.set(acting);
    }

    pub fn attach_codex(&self, lanes: Arc<crate::codex_ops::StoreLanes>, home: std::path::PathBuf) {
        let _ = self.ctx.codex_lanes.set((lanes, home));
    }

    pub fn attach_logins(&self, logins: Arc<Logins>) {
        let _ = self.ctx.logins.set(logins);
    }

    pub fn publish_changed(&self) {
        self.ctx.changed();
    }

    pub fn store(&self) -> Arc<ClaudeAccounts> {
        self.ctx.store.clone()
    }

    pub fn set_reply_wait(&self, wait: Duration) {
        self.reply_wait_ms
            .store(wait.as_millis() as u64, Ordering::SeqCst);
    }

    fn slow(
        &self,
        op: &'static str,
        job: impl FnOnce(Ctx) -> Result<Value, ApiError> + Send + 'static,
    ) -> Result<Value, ApiError> {
        let ctx = self.ctx.clone();
        let scope = notchling_events::scope::current();
        let wait = Duration::from_millis(self.reply_wait_ms.load(Ordering::SeqCst));
        accounts_late::run(&self.tickets, &self.ctx.room, wait, op, move || {
            scope.run(|| job(ctx))
        })
    }

    pub fn signins(&self) -> Arc<SignIns> {
        self.signins.clone()
    }

    pub(crate) fn flag(&self) -> Arc<SwitchFlag> {
        self.ctx.flag.clone()
    }

    pub(crate) fn add_begin(&self) -> Result<Value, ApiError> {
        let random =
            (self.random)().ok_or_else(|| ApiError::internal("no random bytes for the sign-in"))?;
        let ctx = self.ctx.clone();
        let added: Added = Arc::new(move || ctx.changed());
        self.again.cancel_all();
        self.signins.begin(
            self.ctx.store.clone(),
            self.ctx.flag.clone(),
            self.ctx.room.clone(),
            random,
            added,
        )
    }

    pub(crate) fn cancel_sign_in_again(&self) {
        self.again.cancel_all();
    }

    pub(crate) fn sign_in_again(
        &self,
        account: &str,
        seat: LoginSeat,
    ) -> Result<(String, Outcome), String> {
        self.ctx.flag.check().map_err(|e| e.message)?;
        if self.signins.running() || self.again.running() {
            return Err(words::login_busy().to_string());
        }
        let random = (self.random)().ok_or_else(|| words::login_stopped().to_string())?;
        let ctx = self.ctx.clone();
        let id = account.to_string();
        self.again
            .begin_again(
                self.ctx.store.clone(),
                self.ctx.flag.clone(),
                random,
                move |store, oauth| {
                    let account = store
                        .sign_in_again(&id, &seat, oauth)
                        .map_err(|e| match e {
                            SignInError::OtherAccount { got, wanted } => Refused {
                                error: words::login_wrong_account(&got, &wanted),
                                reason: Some(OTHER_ACCOUNT),
                            },
                            SignInError::Failed(why) => why.into(),
                        })?;
                    ctx.changed();
                    Ok(account)
                },
            )
            .map_err(|e| e.message)
    }
}

impl Ctx {
    fn snapshot_json(&self, snap: &Snapshot) -> Value {
        let lanes = self.store.env().lanes.all();
        let accounts: Vec<Value> = snap
            .accounts
            .iter()
            .map(|a| {
                let mut v = account_value(a);
                v["lane"] = json!(lanes
                    .iter()
                    .find(|l| l.account_id == a.id)
                    .map(|l| l.name.clone()));
                v
            })
            .collect();
        let mut data =
            json!({"on": self.flag.is_on(), "active": snap.active, "accounts": accounts});
        if let Some(logins) = self.logins.get().map(|l| l.shown()) {
            if logins.as_object().is_some_and(|map| !map.is_empty()) {
                data["logins"] = logins;
            }
        }
        data
    }

    fn own_lanes(&self) -> Value {
        let lanes = self.store.env().lanes.all();
        json!(lanes.iter().map(lane_json).collect::<Vec<_>>())
    }

    fn tell_lanes(&self, data: &mut Value) {
        data["lanes"] = self.own_lanes();
        if let Some((codex, home)) = self.codex_lanes.get() {
            data["codexLanesSupported"] = json!(codex.supported());
            data["codexAccounts"] = json!(codex.accounts_json(home));
        }
    }

    fn lanes_json(&self) -> Value {
        let mut reply = json!({});
        self.tell_lanes(&mut reply);
        if let Some((codex, home)) = self.codex_lanes.get() {
            reply["codexSessions"] = codex.sessions_json(home);
        }
        reply
    }

    fn changed(&self) {
        let mut data = self.snapshot_json(&self.store.snapshot());
        self.tell_lanes(&mut data);
        self.room
            .publish(topics::ACCOUNTS, topics::ACCOUNTS_CHANGED, &data);
    }

    fn done(&self, value: Value) -> Result<Value, ApiError> {
        self.changed();
        Ok(value)
    }

    fn move_all(&self, args: &Value) -> Result<Value, ApiError> {
        let target = match args.get("target") {
            None | Some(Value::Null) => None,
            Some(Value::String(id)) => Some(id.as_str()),
            Some(_) => return Err(bad("target is an account id or null")),
        };
        let acting = self
            .acting
            .get()
            .cloned()
            .ok_or_else(|| ApiError::internal("no session ops"))?;
        let dry = args.get("dryRun").and_then(Value::as_bool).unwrap_or(false);
        let turn = (!dry)
            .then(|| self.store.moves_turn())
            .transpose()
            .map_err(failed)?;
        let plan = self
            .store
            .move_all_plan(&acting.agents_fresh(), target)
            .map_err(failed)?;
        if dry {
            let jobs: Vec<&str> = plan.jobs.iter().map(|j| j.agent_id.as_str()).collect();
            return Ok(json!({"plan": {"jobs": jobs, "closeLane": plan.close_lane,
                "switchMain": plan.switch_main, "signedOut": plan.signed_out}}));
        }
        if !plan.jobs.is_empty() && !acting.is_on() {
            return Err(forbidden(ACTING_OFF));
        }
        if turn
            .as_ref()
            .is_some_and(|turn| self.starts_in(turn, &plan, &acting))
        {
            return Err(crate::control_ops::still_moving());
        }
        let mut errors = BTreeMap::new();
        let mut stopped = Vec::new();
        let mut ran = Vec::new();
        let mut stuck = Vec::new();
        let mut told = Vec::new();
        for (job, name) in planned(&plan, &acting) {
            let running = acting.job_runs(&job.job_id);
            let by = crate::control_stops::StopBy::Notchling {
                why: Some("move".into()),
            };
            match crate::control_stops::with_stopper(by, || {
                acting.respawn_guarded(&job.job_id, || acting.run_raw(&job.stop))
            }) {
                Err(e) if acting.job_runs(&job.job_id) => {
                    if job.closing {
                        stuck.push(name);
                    }
                    errors.insert(job.agent_id, format!("Couldn't move it: {e}"));
                }
                done => {
                    if running || done.is_ok() {
                        ran.push(job.job_id.clone());
                    }
                    if done.is_ok() {
                        told.push(job.job_id.clone());
                    }
                    stopped.push(job.job_id);
                }
            }
        }
        let mut again = Again {
            slow: acting.still_exiting(told, EXIT_WAIT),
            errors,
            ..Again::default()
        };
        if !stuck.is_empty() {
            let why = words::move_all_not_stopped(&stuck.join(", "));
            return self.go_back(&acting, &plan, &ran, &why, again);
        }
        let accounts = self.store.move_all_accounts(&plan);
        if !accounts.errors.is_empty() {
            let why = accounts.errors.join(" ");
            again.errors.insert("accounts".into(), why);
        }
        if accounts.lane_stays {
            let mut why = words::move_all_not_closed().to_string();
            if let Some(held) = &accounts.held {
                again.errors.remove("accounts");
                why = format!("{why} {held}");
            }
            return self.go_back(&acting, &plan, &ran, &why, again);
        }
        let not_switched = accounts.not_switched.as_deref();
        if let (Some(why), None) = (not_switched, &accounts.folder) {
            again.errors.remove("accounts");
            let why = words::move_all_not_switched(why);
            return self.go_back(&acting, &plan, &ran, &why, again);
        }
        let mut moved = Vec::new();
        let mut went_on = Vec::new();
        for (job, name) in planned(&plan, &acting) {
            let goes_back = not_switched.is_some() && !job.closing;
            let from = if goes_back { &ran } else { &stopped };
            if !from.contains(&job.job_id) {
                continue;
            }
            let started = match goes_back {
                true => again.back(&acting, &job, name),
                false => again.on_main(&acting, &job, name),
            };
            if started {
                moved.push(job.agent_id);
                went_on.push(job.job_id);
            }
        }
        if let Some(lane) = &accounts.folder {
            if let Err(e) = self.store.clear_lane_folder(lane, &stopped, &went_on) {
                again.errors.insert("lane".into(), e.0);
            }
        }
        let mut reply = json!({"closedLane": accounts.closed_lane,
            "switchedTo": accounts.switched_to, "moved": moved});
        if let (Some(why), Some(lane)) = (not_switched, &accounts.closed_lane) {
            let mut told = vec![words::move_all_closed_not_switched(lane, why)];
            told.extend(again.told());
            let told = told.join(" ");
            again.errors.insert("accounts".into(), told.clone());
            reply["moved"] = json!([]);
            reply["notMoved"] = json!(told);
        }
        reply["errors"] = json!(again.errors);
        self.done(reply)
    }

    fn starts_in(&self, turn: &Turn, plan: &MoveAllPlan, acting: &ActingOps) -> bool {
        let lanes = self.store.env().lanes.all();
        let closing = lanes
            .iter()
            .find(|lane| Some(&lane.name) == plan.close_lane.as_ref());
        let starts = |job: &str| turn.claimed(job) || acting.job_starting(job);
        plan.jobs.iter().any(|job| starts(&job.job_id))
            || closing.is_some_and(|lane| turn.claimed_in(&lane.path))
    }

    fn go_back(
        &self,
        acting: &ActingOps,
        plan: &MoveAllPlan,
        ran: &[String],
        why: &str,
        mut again: Again,
    ) -> Result<Value, ApiError> {
        let mut back = false;
        for (job, name) in planned(plan, acting) {
            if ran.contains(&job.job_id) {
                back |= again.back(acting, &job, name);
            }
        }
        let mut told = vec![why.to_string()];
        if back {
            told.push(words::move_all_restarted().to_string());
        }
        told.extend(again.told());
        let told = told.join(" ");
        let mut errors = again.errors;
        let detail = match errors.remove("accounts") {
            Some(cause) => format!("{told} {cause}"),
            None => told.clone(),
        };
        errors.insert("accounts".into(), detail);
        self.done(
            json!({"closedLane": null, "switchedTo": null, "moved": [], "errors": errors,
            "notMoved": told}),
        )
    }
}

#[derive(Default)]
struct Again {
    slow: Vec<String>,
    lost: Vec<String>,
    exiting: Vec<String>,
    errors: BTreeMap<String, String>,
}

impl Again {
    fn back(&mut self, acting: &ActingOps, job: &JobMove, name: String) -> bool {
        if acting.runs_already(job) {
            if self.slow.contains(&job.job_id) {
                self.exits_late(job, name);
            }
            return false;
        }
        let done = acting.run_raw(&job.back);
        let failed = |e: ControlError| words::move_all_not_back(&e.to_string());
        self.started(job, name, done.map_err(failed))
    }

    fn on_main(&mut self, acting: &ActingOps, job: &JobMove, name: String) -> bool {
        if self.slow.contains(&job.job_id) && acting.runs_already(job) {
            self.exits_late(job, name);
            return false;
        }
        let done = acting.run_raw(&job.resume);
        let failed = |e| format!("Stopped, but couldn't resume it on the main login: {e}");
        self.started(job, name, done.map_err(failed))
    }

    fn started(
        &mut self,
        job: &JobMove,
        name: String,
        done: Result<Option<String>, String>,
    ) -> bool {
        let Err(why) = done else {
            return true;
        };
        self.errors.insert(job.agent_id.clone(), why);
        self.lost.push(name);
        false
    }

    fn exits_late(&mut self, job: &JobMove, name: String) {
        let why = words::session_still_stopping().to_string();
        self.errors.insert(job.agent_id.clone(), why);
        self.exiting.push(name);
    }

    fn told(&self) -> Vec<String> {
        let mut told = Vec::new();
        if !self.lost.is_empty() {
            told.push(words::move_all_stay_stopped(&self.lost.join(", ")));
        }
        if !self.exiting.is_empty() {
            told.push(words::move_all_still_stopping(&self.exiting.join(", ")));
        }
        told
    }
}

fn planned(plan: &MoveAllPlan, acting: &ActingOps) -> Vec<(JobMove, String)> {
    let names = plan.jobs.iter().map(|job| job.name.clone());
    plan_move_all_jobs(plan, &acting.roots)
        .into_iter()
        .zip(names)
        .collect()
}

fn failed(e: AccountError) -> ApiError {
    if e.0 == words::sessions_moving() {
        return crate::control_ops::still_moving();
    }
    ApiError::new(ErrorCode::Failed, e.0)
}

fn lane_json(lane: &notchling_engine::lanes::Lane) -> Value {
    let mut v = serde_json::to_value(lane).unwrap_or_default();
    v["startCommand"] = json!(start_command(lane));
    v
}

fn user_name() -> String {
    ["USER", "LOGNAME"]
        .iter()
        .find_map(|k| std::env::var(k).ok().filter(|v| !v.is_empty()))
        .unwrap_or_default()
}

impl OpGroup for AccountsOps {
    fn spec(&self, op: &str) -> Option<OpSpec> {
        ACCOUNT_OPS.contains(&op).then_some(OpSpec::APP)
    }

    fn call(&self, _caller: &Caller, op: &str, args: &Value) -> Result<Value, ApiError> {
        let ctx = &self.ctx;
        let on = ctx.flag.is_on();
        match op {
            ops::ACCOUNTS_LIST => {
                let sync = args.get("sync").and_then(Value::as_bool).unwrap_or(false);
                if !(on && sync) {
                    return Ok(ctx.snapshot_json(&ctx.store.snapshot()));
                }
                let reply = self.slow(ops::ACCOUNTS_LIST, |ctx| {
                    let snap = ctx.store.sync().map_err(failed)?;
                    ctx.changed();
                    Ok(ctx.snapshot_json(&snap))
                })?;
                if reply.get("state").and_then(Value::as_str) == Some("working") {
                    let mut list = ctx.snapshot_json(&ctx.store.snapshot());
                    list["syncing"] = json!(true);
                    return Ok(list);
                }
                return Ok(reply);
            }
            ops::LANES_LIST => return Ok(ctx.lanes_json()),
            _ if !on => return Err(ctx.flag.refusal()),
            _ => {}
        }
        match op {
            ops::ACCOUNTS_SWITCH => {
                let id = text_arg(args, "id")?.to_string();
                let swap = match args.get("laneTo").and_then(Value::as_str) {
                    Some(to) => Some(LaneSwap {
                        to: to.to_string(),
                        lane: text_arg(args, "lane")?.to_string(),
                        before: args
                            .get("before")
                            .and_then(Value::as_str)
                            .map(str::to_string),
                    }),
                    None => None,
                };
                let plain = args.get("plain").and_then(Value::as_bool) == Some(true);
                self.slow(ops::ACCOUNTS_SWITCH, move |ctx| {
                    if plain {
                        let snap = ctx.store.switch_to(&id).map_err(failed)?;
                        return ctx.done(ctx.snapshot_json(&snap));
                    }
                    let done = ctx
                        .store
                        .switch_swapping(&id, swap.as_ref(), &SwitchWhy::USER)
                        .map_err(failed)?;
                    let mut reply = ctx.snapshot_json(&done.snapshot);
                    if let Some(moved) = done.lane_move {
                        reply["laneMoved"] = json!({"lane": moved.lane,
                            "from": moved.from, "to": moved.to});
                        reply["lanes"] = ctx.own_lanes();
                    }
                    ctx.done(reply)
                })
            }
            ops::ACCOUNTS_REMOVE => {
                let id = text_arg(args, "id")?.to_string();
                self.slow(ops::ACCOUNTS_REMOVE, move |ctx| {
                    let snap = ctx.store.remove(&id).map_err(failed)?;
                    ctx.done(ctx.snapshot_json(&snap))
                })
            }
            ops::ACCOUNTS_ADD_BEGIN => self.add_begin(),
            ops::ACCOUNTS_ADD_FINISH => {
                let cancel = args.get("cancel").and_then(Value::as_bool).unwrap_or(false);
                self.signins
                    .finish(text_arg(args, "login")?, cancel, FINISH_WAIT)
            }
            ops::ACCOUNTS_MOVE_ALL => {
                let args = args.clone();
                self.slow(ops::ACCOUNTS_MOVE_ALL, move |ctx| ctx.move_all(&args))
            }
            ops::ACCOUNTS_RESULT => {
                let ticket = ticket_arg(args)?;
                Ok(self
                    .tickets
                    .result(ticket, RESULT_WAIT)?
                    .unwrap_or_else(|| accounts_late::working(ticket, ops::ACCOUNTS_RESULT)))
            }
            ops::LANES_CREATE => {
                let account = text_arg(args, "account")?.to_string();
                self.slow(ops::LANES_CREATE, move |ctx| {
                    let lane = ctx.store.open_lane(&account).map_err(failed)?;
                    ctx.done(json!({"lane": lane_json(&lane)}))
                })
            }
            ops::LANES_SWITCH => {
                let name = text_arg(args, "name")?.to_string();
                let account = text_arg(args, "account")?.to_string();
                self.slow(ops::LANES_SWITCH, move |ctx| {
                    let lane = ctx.store.switch_lane(&name, &account).map_err(failed)?;
                    ctx.done(json!({"lane": lane_json(&lane)}))
                })
            }
            ops::LANES_REMOVE => {
                let name = text_arg(args, "name")?.to_string();
                self.slow(ops::LANES_REMOVE, move |ctx| {
                    let removed = ctx.store.close_lane(&name);
                    ctx.changed();
                    Ok(json!({"removed": removed.map_err(failed)?}))
                })
            }
            _ => Err(ApiError::internal(format!("{op} has no handler"))),
        }
    }

    fn topics(&self) -> &[&'static str] {
        &[topics::ACCOUNTS]
    }

    fn topic_tier(&self, topic: &str) -> Option<Tier> {
        (topic == topics::ACCOUNTS).then_some(Tier::App)
    }
}
