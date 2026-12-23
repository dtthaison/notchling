use crate::cluster_node::LocalCalls;
use crate::cluster_redact::TailMasks;
use crate::grant_broker::{Clock, View, GRANT_DELIVER, GRANT_REVOKE};
use crate::grant_roots::{valid_job, valid_key, GrantMarks, JobRoots, StartTool};
use crate::shell_jobs::SESSION_PREFIX;
use crate::vault_caller::Processes;
use crate::vault_ops::{reason_of, WorkerUse, DENIED, WOULD_ASK};
use notchling_cluster::grant_files::{GrantFile, GrantStore};
use notchling_cluster::grants::{decode_env, GRANT_TTL_MS};
use notchling_cluster::versions::FEATURE_VAULT_LIVE;
use notchling_cluster::wire::{Origin, OriginTier};
use notchling_cluster::{ClusterState, JobState, NodeId, Tool};
use notchling_engine::control::grant_value::GrantValue;
use notchling_engine::vault::{hide_forms, valid_name};
use notchling_local_api::{ops, ApiError, Caller, ErrorCode};
use serde_json::{json, Map, Value};
use std::collections::BTreeMap;
use std::sync::atomic::Ordering;
use std::sync::Arc;

pub const UNREACHABLE: &str = "unreachable";
pub const NOT_A_JOB: &str = "secret isn't available here: this command isn't part of a cluster job";
pub const NOT_LOADED: &str = "secret isn't available yet: this machine's cluster is still loading";
const MAX_NAMES: usize = 16;
const RECHECK: std::time::Duration = std::time::Duration::from_millis(500);

#[derive(Clone, Debug)]
pub enum OnDisk {
    Nothing,
    Unreadable,
    Cluster { vault: NodeId, me: Option<NodeId> },
}

pub type Disk = Arc<dyn Fn() -> OnDisk + Send + Sync>;

type Strings = BTreeMap<String, String>;

pub trait Asker: Send + Sync {
    fn request(&self, vault: &NodeId, args: Value) -> Result<Value, ApiError>;
}

pub trait UseAudit: Send + Sync {
    fn used(&self, vault: &NodeId, job: &str, ok: bool);
}

pub struct GrantUse {
    store: Arc<GrantStore>,
    parts: (Arc<TailMasks>, Arc<GrantMarks>, Arc<JobRoots>),
    view: Arc<dyn View>,
    asks: (Arc<dyn Asker>, Arc<dyn UseAudit>),
    procs: Arc<dyn Processes>,
    clock: Clock,
    disk: Disk,
}

pub fn ran_out_note() -> String {
    format!("{}\n", notchling_locale::vault::grant_ran_out())
}

fn refused(message: impl Into<String>) -> ApiError {
    ApiError::new(ErrorCode::Forbidden, message)
}

fn failed(message: impl Into<String>) -> ApiError {
    ApiError::new(ErrorCode::Failed, message)
}

pub fn keys_of(state: &ClusterState, job: &str) -> Vec<String> {
    let Some(found) = state.jobs.get(job) else {
        return Vec::new();
    };
    let key = if found.spec.tool == Tool::Shell {
        Some(format!("{SESSION_PREFIX}{job}"))
    } else {
        found.session.clone()
    };
    key.into_iter().filter(|k| valid_key(k)).collect()
}

pub fn keys_here(state: Option<&ClusterState>, roots: &JobRoots, job: &str) -> Vec<String> {
    let mut keys = state.map(|s| keys_of(s, job)).unwrap_or_default();
    for key in roots.keys(job) {
        if !keys.contains(&key) {
            keys.push(key);
        }
    }
    keys
}

fn is_live(state: JobState) -> bool {
    matches!(state, JobState::Running | JobState::Dispatching)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Standing {
    Live,
    Pending,
}

fn end_of(grant: Option<&GrantFile>, live: bool, now: i64) -> Option<i64> {
    grant.and_then(|g| g.end(live)).filter(|end| *end > now)
}

fn canonical(list: &[Value]) -> Result<Vec<String>, ApiError> {
    let bad = || ApiError::bad_request("vault.use takes {names: [name, …], argv, folder}");
    if list.is_empty() || list.len() > MAX_NAMES {
        return Err(bad());
    }
    let mut names: Vec<String> = Vec::new();
    for item in list {
        let name = item.as_str().ok_or_else(bad)?.to_lowercase();
        if !valid_name(&name) {
            return Err(failed("No secret by that name."));
        }
        if !names.contains(&name) {
            names.push(name);
        }
    }
    Ok(names)
}

impl GrantUse {
    pub fn new(
        store: Arc<GrantStore>,
        parts: (Arc<TailMasks>, Arc<GrantMarks>, Arc<JobRoots>),
        view: Arc<dyn View>,
        asks: (Arc<dyn Asker>, Arc<dyn UseAudit>),
        (procs, clock): (Arc<dyn Processes>, Clock),
    ) -> GrantUse {
        GrantUse {
            store,
            parts,
            view,
            asks,
            procs,
            clock,
            disk: Arc::new(|| OnDisk::Nothing),
        }
    }

    pub fn with_disk(mut self, disk: Disk) -> GrantUse {
        self.disk = disk;
        self
    }

    fn known(&self, origin: &Origin) -> Result<(ClusterState, NodeId), ApiError> {
        if origin.tier != OriginTier::Node {
            return Err(refused("only another node does that"));
        }
        let state = self
            .view
            .state()
            .ok_or_else(|| failed("this node is in no cluster"))?;
        let me = self
            .view
            .me()
            .ok_or_else(|| failed("this node is in no cluster"))?;
        Ok((state, me))
    }

    fn standing(&self, state: &ClusterState, me: &NodeId, job: &str) -> Option<Standing> {
        match state.jobs.get(job) {
            Some(found) if found.spec.node == *me && is_live(found.state) => Some(Standing::Live),
            Some(_) => None,
            None if self.parts.2.is_live(job) => Some(Standing::Live),
            None => Some(Standing::Pending),
        }
    }

    fn live_here(&self, state: &ClusterState, me: &NodeId, job: &str) -> bool {
        self.standing(state, me, job) == Some(Standing::Live)
    }

    fn not_here(state: &ClusterState, me: &NodeId, job: &str) -> ApiError {
        match state.jobs.get(job) {
            Some(found) if found.spec.node == *me => failed(format!("job {job} isn't running")),
            _ => failed(format!("job {job} isn't running on this machine")),
        }
    }

    pub fn arrived(&self) -> u64 {
        self.parts.2.now_seq()
    }

    #[cfg(any(test, feature = "testkit"))]
    pub fn deliver(&self, origin: &Origin, args: &Value) -> Result<Value, ApiError> {
        self.deliver_at(origin, args, self.parts.2.now_seq())
    }

    pub fn deliver_at(&self, origin: &Origin, args: &Value, since: u64) -> Result<Value, ApiError> {
        let (state, _) = self.known(origin)?;
        if origin.node != state.vault || state.home != state.vault {
            return Err(refused(
                "only the vault node, while it is the primary, delivers a secret",
            ));
        }
        let usage = "grant.deliver takes {job, name, value, expiresMs}";
        let job = args
            .get("job")
            .and_then(Value::as_str)
            .filter(|j| valid_job(j))
            .ok_or_else(|| ApiError::bad_request(usage))?;
        let name = args
            .get("name")
            .and_then(Value::as_str)
            .map(str::to_lowercase)
            .filter(|n| valid_name(n))
            .ok_or_else(|| ApiError::bad_request(usage))?;
        let raw = args
            .get("value")
            .and_then(Value::as_str)
            .ok_or_else(|| ApiError::bad_request(usage))?;
        let asked = args
            .get("expiresMs")
            .and_then(Value::as_i64)
            .ok_or_else(|| ApiError::bad_request(usage))?;
        let live = args.get("live").and_then(Value::as_bool) == Some(true);
        let value = GrantValue::new(raw.to_string());
        let env = decode_env(&value).map_err(failed)?;
        let masked: Vec<(String, GrantValue)> = env
            .into_values()
            .filter(|v| !v.expose().is_empty())
            .map(|v| (name.clone(), v))
            .collect();
        TailMasks::check(&masked).map_err(failed)?;
        if self.parts.2.is_ended(job) {
            return Err(failed(format!("job {job} isn't running")));
        }
        let now = (self.clock)();
        let expires = asked.min(now.saturating_add(GRANT_TTL_MS));
        if expires <= now {
            return Err(failed("the grant has already expired"));
        }
        let _gate = self.parts.2.gate();
        if self.parts.2.is_ended(job) || self.parts.2.revoked_since(job, &name, since) {
            return Err(failed(format!("job {job} isn't running")));
        }
        let (state, me) = match (self.view.state(), self.view.me()) {
            (Some(state), Some(me)) => (state, me),
            _ => return Err(failed(format!("job {job} isn't running"))),
        };
        let standing = self
            .standing(&state, &me, job)
            .ok_or_else(|| Self::not_here(&state, &me, job))?;
        let keys = match standing {
            Standing::Live => keys_here(Some(&state), &self.parts.2, job),
            Standing::Pending => Vec::new(),
        };
        if !masked.is_empty() {
            self.parts.1.mark_with(job, &keys).map_err(failed)?;
            self.parts.0.add(job, masked).map_err(failed)?;
        }
        let other = self
            .store
            .get(job, &name, now)
            .ok()
            .flatten()
            .filter(|before| before.value.expose() == value.expose())
            .and_then(|before| end_of(Some(&before), !live, now));
        let (live_end, normal_end) = if live {
            (Some(expires), other)
        } else {
            (other, Some(expires))
        };
        let grant = GrantFile {
            job: job.to_string(),
            name: name.clone(),
            expires_ms: expires,
            live_ms: None,
            normal_ms: None,
            value,
        };
        grant
            .ending(live_end, normal_end)
            .ok_or_else(|| "it has no end".to_string())
            .and_then(|grant| self.store.put(&grant))
            .map_err(|why| failed(format!("the grant for {name} can't be stored: {why}")))?;
        if standing == Standing::Pending {
            self.parts.2.hold(job, now);
        }
        Ok(json!({"stored": name}))
    }

    pub fn starting(&self, origin: &Origin, args: &Value, tool: StartTool) -> Option<String> {
        if origin.tier != OriginTier::App {
            return None;
        }
        let state = self.view.state()?;
        if origin.node != state.home {
            return None;
        }
        let job = args
            .get("job")
            .and_then(Value::as_str)
            .filter(|j| valid_job(j))?;
        self.parts.2.begin(job, tool).then(|| job.to_string())
    }

    pub fn started(&self, job: &str, result: &Result<Value, ApiError>) {
        match result {
            Ok(reply) => {
                let session = ["session", "id", "jobId"]
                    .iter()
                    .find_map(|field| reply.get(*field).and_then(Value::as_str));
                if let Some(key) = session {
                    self.parts.2.note_session(job, key);
                }
            }
            Err(_) => {
                let _gate = self.parts.2.gate();
                self.parts.2.end(job);
                let _ = self.store.remove_job(job);
                self.parts.0.end_job(job);
            }
        }
    }

    pub fn revoke(&self, origin: &Origin, args: &Value) -> Result<Value, ApiError> {
        let (state, _) = self.known(origin)?;
        if origin.node != state.home && origin.node != state.vault {
            return Err(refused("only the home or the vault node revokes a secret"));
        }
        let usage = "grant.revoke takes {job, names?}";
        let job = args
            .get("job")
            .and_then(Value::as_str)
            .filter(|j| valid_job(j))
            .ok_or_else(|| ApiError::bad_request(usage))?;
        let names: Option<Vec<String>> = match args.get("names") {
            None | Some(Value::Null) => None,
            Some(Value::Array(list)) => Some(
                list.iter()
                    .map(|n| n.as_str().map(str::to_string))
                    .collect::<Option<_>>()
                    .ok_or_else(|| ApiError::bad_request(usage))?,
            ),
            Some(_) => return Err(ApiError::bad_request(usage)),
        };
        let _gate = self.parts.2.gate();
        self.parts.2.note_revoke(job, names.as_deref());
        let result = match &names {
            None => {
                self.parts.2.release_pending(job);
                self.store.remove_job(job)
            }
            Some(names) => {
                let mut first = Ok(());
                for name in names {
                    let each = self.store.remove(job, name);
                    if first.is_ok() {
                        first = each;
                    }
                }
                first
            }
        };
        result.map_err(|why| failed(format!("the grants of {job} can't all be removed: {why}")))?;
        Ok(json!({}))
    }

    fn held(&self, job: &str, names: &[String]) -> Result<Vec<Option<GrantFile>>, ApiError> {
        let now = (self.clock)();
        names
            .iter()
            .map(|name| {
                self.store
                    .get(job, name, now)
                    .map_err(|why| failed(format!("the grant for {name} can't be read: {why}")))
            })
            .collect()
    }

    fn fetch(
        &self,
        (job, vault): (&str, &NodeId),
        names: &[String],
        said: (String, String),
        live: bool,
    ) -> Result<Vec<GrantFile>, ApiError> {
        let now = (self.clock)();
        let (mut absent, mut older) = (Vec::new(), Vec::new());
        for (name, grant) in names.iter().zip(&self.held(job, names)?) {
            match end_of(grant.as_ref(), live, now) {
                None => absent.push(name.clone()),
                Some(end) if live && end - now < GRANT_TTL_MS / 2 => older.push(name.clone()),
                Some(_) => {}
            }
        }
        let too_old = live && self.predates_live(vault);
        if !absent.is_empty() {
            if too_old {
                return Err(failed(notchling_locale::vault::needs_newer()));
            }
            self.ask((job, vault), &absent, &said, (live, false))?;
        }
        if !older.is_empty() && !too_old {
            if let Err(why) = self.ask((job, vault), &older, &said, (live, true)) {
                if !matches!(reason_of(&why), Some(WOULD_ASK | UNREACHABLE)) {
                    return Err(why);
                }
            }
        }
        self.usable(job, names, live)
    }

    fn predates_live(&self, vault: &NodeId) -> bool {
        self.view.state().is_some_and(|state| {
            state
                .members
                .get(vault)
                .and_then(|member| member.versions.as_ref())
                .is_some_and(|told| !told.features.iter().any(|f| f == FEATURE_VAULT_LIVE))
        })
    }

    fn ask(
        &self,
        (job, vault): (&str, &NodeId),
        names: &[String],
        (folder, command): &(String, String),
        (live, quiet): (bool, bool),
    ) -> Result<(), ApiError> {
        let mut args = json!({"job": job, "names": names, "command": command, "folder": folder});
        if live {
            args["live"] = json!(true);
        }
        if quiet {
            args["quiet"] = json!(true);
        }
        let held: Vec<String> = self
            .held(job, names)?
            .into_iter()
            .flatten()
            .map(|grant| grant.name)
            .collect();
        if !held.is_empty() {
            args["held"] = json!(held);
        }
        let reply = self.asks.0.request(vault, args).inspect_err(|why| {
            if reason_of(why) == Some(DENIED) {
                self.take_yes(job, names, live);
            }
        })?;
        if let Some(why) = reply.get("waiting").and_then(Value::as_str) {
            let waits = failed(format!("secret isn't available yet: waiting for {why}"));
            return Err(if quiet {
                waits.with_reason(UNREACHABLE)
            } else {
                waits
            });
        }
        if live && reply.get("live").and_then(Value::as_bool) != Some(true) {
            return Err(failed(notchling_locale::vault::needs_newer()));
        }
        self.usable(job, names, live).map(|_| ())
    }

    fn usable(&self, job: &str, names: &[String], live: bool) -> Result<Vec<GrantFile>, ApiError> {
        let now = (self.clock)();
        names
            .iter()
            .zip(self.held(job, names)?)
            .map(|(name, grant)| {
                grant
                    .filter(|g| end_of(Some(g), live, now).is_some())
                    .ok_or_else(|| failed(format!("{name} wasn't delivered")))
            })
            .collect()
    }

    fn take_yes(&self, job: &str, names: &[String], live: bool) {
        let _gate = self.parts.2.gate();
        let now = (self.clock)();
        let Ok(held) = self.held(job, names) else {
            return;
        };
        for grant in held.into_iter().flatten() {
            let name = grant.name.clone();
            let other = end_of(Some(&grant), !live, now);
            let rest = if live {
                grant.ending(None, other)
            } else {
                grant.ending(other, None)
            };
            if rest.is_none_or(|rest| self.store.put(&rest).is_err()) {
                let _ = self.store.remove(job, &name);
            }
        }
    }

    fn use_for(
        &self,
        caller: &Caller,
        args: &Value,
        (state, me, streamed): (&ClusterState, &NodeId, bool),
        seen: &mut String,
    ) -> Result<Value, ApiError> {
        let bad = || ApiError::bad_request("vault.use takes {names: [name, …], argv, folder}");
        let run = crate::vault_ops::vault_exec::run_of(args)?;
        let output = crate::vault_ops::vault_open::Output::of(streamed, caller, args)?;
        let names = canonical(
            args.get("names")
                .and_then(Value::as_array)
                .ok_or_else(bad)?,
        )?;
        let pid = caller.pid.ok_or_else(|| refused(NOT_A_JOB))?;
        let job = self
            .parts
            .2
            .job_of(self.procs.as_ref(), pid)
            .ok_or_else(|| refused(NOT_A_JOB))?;
        *seen = job.clone();
        if !self.live_here(state, me, &job) {
            return Err(refused(format!("job {job} isn't running")));
        }
        let said = (
            crate::vault_ops::vault_exec::folder_of(&run),
            crate::vault_cli::shown(&run.argv),
        );
        let grants = self.fetch((&job, &state.vault), &names, said, streamed)?;
        let (env, hide) = environment(&grants)?;
        let soonest = grants.iter().filter_map(|g| g.end(streamed)).min();
        let ends = std::sync::atomic::AtomicI64::new(soonest.unwrap_or(i64::MAX));
        drop(grants);
        let checked: std::sync::Mutex<Option<(std::time::Instant, bool)>> =
            std::sync::Mutex::new(None);
        let still = || {
            if !notchling_local_api::caller_still_there() {
                return false;
            }
            let mut last = checked.lock().unwrap_or_else(|e| e.into_inner());
            match *last {
                Some((at, live)) if at.elapsed() < RECHECK => live,
                _ => {
                    let found = self.still_live(me, &job, &names, streamed);
                    if let Some(until) = found {
                        ends.store(until, Ordering::SeqCst);
                    }
                    *last = Some((std::time::Instant::now(), found.is_some()));
                    found.is_some()
                }
            }
        };
        let stands = || {
            notchling_local_api::caller_still_there()
                && self.still_live(me, &job, &names, streamed).is_some()
        };
        let ran_out = || ((self.clock)() >= ends.load(Ordering::SeqCst)).then(ran_out_note);
        Ok(output.run(&run, &env, &hide, &still, &stands, &ran_out))
    }

    fn still_live(&self, me: &NodeId, job: &str, names: &[String], live: bool) -> Option<i64> {
        self.view
            .state()
            .filter(|state| self.live_here(state, me, job))?;
        let now = (self.clock)();
        let ends: Option<Vec<i64>> = self
            .held(job, names)
            .ok()?
            .iter()
            .map(|grant| end_of(grant.as_ref(), live, now))
            .collect();
        ends?.into_iter().min()
    }
}

impl WorkerUse for GrantUse {
    fn use_secrets(&self, caller: &Caller, args: &Value) -> Option<Result<Value, ApiError>> {
        self.answer(caller, args, false)
    }

    fn open(&self, caller: &Caller, args: &Value) -> Option<Result<Value, ApiError>> {
        self.answer(caller, args, true)
    }
}

impl GrantUse {
    fn answer(&self, caller: &Caller, args: &Value, live: bool) -> Option<Result<Value, ApiError>> {
        let (Some(state), Some(me)) = (self.view.state(), self.view.me()) else {
            return match (self.disk)() {
                OnDisk::Nothing => None,
                OnDisk::Cluster { vault, me } => {
                    let own = self.view.me().or(me);
                    own.is_none_or(|own| own != vault)
                        .then(|| Err(failed(NOT_LOADED)))
                }
                OnDisk::Unreadable => Some(Err(failed(NOT_LOADED))),
            };
        };
        if state.vault == me {
            return None;
        }
        let mut job = String::new();
        let result = self.use_for(caller, args, (&state, &me, live), &mut job);
        self.asks.1.used(&state.vault, &job, result.is_ok());
        Some(result)
    }
}

pub struct UseCalls {
    inner: Arc<dyn LocalCalls>,
    uses: Arc<GrantUse>,
}

impl UseCalls {
    pub fn new(inner: Arc<dyn LocalCalls>, uses: Arc<GrantUse>) -> UseCalls {
        UseCalls { inner, uses }
    }
}

pub fn start_tool(op: &str) -> Option<StartTool> {
    match op {
        ops::SESSION_NEW => Some(StartTool::Claude),
        ops::AGY_SEND => Some(StartTool::Agy),
        _ => None,
    }
}

impl LocalCalls for UseCalls {
    fn call(&self, op: &str, args: &Value, origin: &Origin) -> Result<Value, ApiError> {
        let arrived = self.uses.arrived();
        match op {
            GRANT_DELIVER => self.uses.deliver_at(origin, args, arrived),
            GRANT_REVOKE => self.uses.revoke(origin, args),
            _ => match start_tool(op) {
                Some(tool) => {
                    let job = self.uses.starting(origin, args, tool);
                    let result = self.inner.call(op, args, origin);
                    if let Some(job) = job {
                        self.uses.started(&job, &result);
                    }
                    result
                }
                None => self.inner.call(op, args, origin),
            },
        }
    }
}

pub fn environment(grants: &[GrantFile]) -> Result<(Strings, Strings), ApiError> {
    let mut env = BTreeMap::new();
    let mut hide = BTreeMap::new();
    for grant in grants {
        let vars = decode_env(&grant.value).map_err(failed)?;
        let mask = format!("[secret:{}]", grant.name);
        for (var, value) in vars {
            if value.expose().is_empty() {
                continue;
            }
            hide.extend(hide_forms(value.expose(), &mask));
            env.insert(var, value.expose().to_string());
        }
    }
    Ok((env, hide))
}

pub fn reply(env: &Strings, hide: &Strings) -> Value {
    let mut out = Map::new();
    out.insert("env".into(), json!(env));
    out.insert("hide".into(), json!(hide));
    Value::Object(out)
}

#[cfg(any(test, feature = "testkit"))]
#[cfg_attr(
    not(test),
    allow(dead_code, unused_imports, unused_macros, unused_variables)
)]
#[path = "use_tests.rs"]
pub mod tests;
