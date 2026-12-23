use crate::cluster_node::LocalCalls;
use crate::cluster_redact::TailMasks;
use crate::grant_broker::{Clock, View, GRANT_DELIVER, GRANT_REVOKE};
use crate::grant_roots::{valid_job, valid_key, GrantMarks, JobRoots, StartTool};
use crate::shell_jobs::SESSION_PREFIX;
use crate::vault_caller::Processes;
use crate::vault_ops::WorkerUse;
use notchling_cluster::grant_files::{GrantFile, GrantStore};
use notchling_cluster::grants::{decode_env, GRANT_TTL_MS};
use notchling_cluster::wire::{Origin, OriginTier};
use notchling_cluster::{ClusterState, JobState, NodeId, Tool};
use notchling_engine::control::grant_value::GrantValue;
use notchling_engine::vault::{hide_forms, valid_name};
use notchling_local_api::{ops, ApiError, Caller, ErrorCode};
use serde_json::{json, Map, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::atomic::Ordering;
use std::sync::Arc;

pub const GRANT_RAN_OUT: &str =
    "notchling: the grant for this secret ran out, so the command was stopped.\n";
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
    yes: std::sync::Mutex<Yes>,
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

fn soonest<'a>(grants: impl Iterator<Item = &'a GrantFile>) -> i64 {
    grants.map(|g| g.expires_ms).min().unwrap_or(i64::MAX)
}

type Pairs = BTreeSet<(String, String)>;

#[derive(Default)]
struct Yes {
    live: Pairs,
    live_only: Pairs,
}

impl Yes {
    fn fits(&self, job: &str, name: &str, live: bool) -> bool {
        let pair = (job.to_string(), name.to_string());
        if live {
            self.live.contains(&pair)
        } else {
            !self.live_only.contains(&pair)
        }
    }

    fn note(&mut self, job: &str, name: &str, live: bool, had_none: bool) {
        let pair = (job.to_string(), name.to_string());
        if !live {
            self.live_only.remove(&pair);
            return;
        }
        if had_none {
            self.live_only.insert(pair.clone());
        }
        self.live.insert(pair);
    }

    fn forget(&mut self, job: &str, names: Option<&[String]>) {
        let kept = |(of, name): &(String, String)| {
            of != job || names.is_some_and(|list| !list.contains(name))
        };
        self.live.retain(kept);
        self.live_only.retain(kept);
    }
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
            yes: Default::default(),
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
        self.store
            .put(&GrantFile {
                job: job.to_string(),
                name: name.clone(),
                expires_ms: expires,
                value,
            })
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
        self.yes().forget(job, names.as_deref());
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

    fn yes(&self) -> std::sync::MutexGuard<'_, Yes> {
        self.yes.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn fetch(
        &self,
        (job, vault): (&str, &NodeId),
        names: &[String],
        (folder, command): (String, String),
        live: bool,
    ) -> Result<Vec<GrantFile>, ApiError> {
        let held = self.held(job, names)?;
        let now = (self.clock)();
        let mut wanted: Vec<String> = Vec::new();
        let mut absent: Vec<String> = Vec::new();
        let mut only_older = true;
        for (name, grant) in names.iter().zip(&held) {
            let fits = self.yes().fits(job, name, live);
            let older = grant
                .as_ref()
                .is_some_and(|g| live && g.expires_ms.saturating_sub(now) < GRANT_TTL_MS / 2);
            if grant.is_none() {
                absent.push(name.clone());
            }
            if grant.is_none() || !fits || older {
                wanted.push(name.clone());
                only_older &= grant.is_some() && fits;
            }
        }
        if wanted.is_empty() {
            return Ok(held.into_iter().flatten().collect());
        }
        let mut args = json!({"job": job, "names": wanted, "command": command, "folder": folder});
        if live {
            args["live"] = json!(true);
        }
        match self.asked(vault, args, (job, names)) {
            Ok(fresh) => {
                let mut yes = self.yes();
                for name in &wanted {
                    yes.note(job, name, live, absent.contains(name));
                }
                Ok(fresh)
            }
            Err(_) if only_older => Ok(held.into_iter().flatten().collect()),
            Err(why) => Err(why),
        }
    }

    fn asked(
        &self,
        vault: &NodeId,
        args: Value,
        (job, names): (&str, &[String]),
    ) -> Result<Vec<GrantFile>, ApiError> {
        let reply = self.asks.0.request(vault, args)?;
        if let Some(why) = reply.get("waiting").and_then(Value::as_str) {
            return Err(failed(format!(
                "secret isn't available yet: waiting for {why}"
            )));
        }
        let held = self.held(job, names)?;
        match names.iter().zip(&held).find(|(_, g)| g.is_none()) {
            Some((name, _)) => Err(failed(format!("{name} wasn't delivered"))),
            None => Ok(held.into_iter().flatten().collect()),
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
        let ends = std::sync::atomic::AtomicI64::new(soonest(grants.iter()));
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
                    let found = self.still_live(me, &job, &names);
                    if let Some(until) = found {
                        ends.store(until, Ordering::SeqCst);
                    }
                    *last = Some((std::time::Instant::now(), found.is_some()));
                    found.is_some()
                }
            }
        };
        let stands = || {
            notchling_local_api::caller_still_there() && self.still_live(me, &job, &names).is_some()
        };
        let ran_out =
            || ((self.clock)() >= ends.load(Ordering::SeqCst)).then(|| GRANT_RAN_OUT.to_string());
        Ok(output.run(&run, &env, &hide, &still, &stands, &ran_out))
    }

    fn still_live(&self, me: &NodeId, job: &str, names: &[String]) -> Option<i64> {
        self.view
            .state()
            .filter(|state| self.live_here(state, me, job))?;
        let held = self.held(job, names).ok()?;
        held.iter()
            .all(Option::is_some)
            .then(|| soonest(held.iter().flatten()))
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
