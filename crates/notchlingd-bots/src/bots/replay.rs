use std::panic::AssertUnwindSafe;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::Arc;

use notchling_engine::bridge::net::crypto::sha256_hex;
use notchling_engine::consent::BotChangeAction;
use notchling_local_api::{ops, ApiError, Caller, OpSpec, Tier};
use notchling_work::bots::replay::{
    valid_name, CaseResult, ReplayCase, ReplayRun, ReplaySet, ReplayStore, RunState, SetError,
};
use serde_json::{json, Value};

use crate::bots_build_grant::{Card, GRANTS_PER_DAY};
use crate::bots_ops::{bad, refuse, store_error, BotsOps};
use crate::bots_ports::Clock;
use crate::bots_replay_case::{run_case, CaseEnv};
use crate::op_group::OpGroup;
use crate::setup_cards::{dry_run, fact, session_of};
use crate::work_ops::same_org;

pub use crate::bots_replay_case::{Recorder, ReplayPorts};

const REPLAY_USAGE: &str = "bots.replay takes {\"set\": text, \"items\": [issue]?, \"consent\": {...}?, \"dryRun\": bool?}";
const REPLAYS_USAGE: &str = "bots.replays takes {\"id\": text?}";

pub type Spawn = Arc<dyn Fn(Box<dyn FnOnce() + Send>) + Send + Sync>;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NoPorts {
    Builder,
    Project,
}

impl NoPorts {
    pub fn reason(self) -> &'static str {
        match self {
            NoPorts::Builder => "no_builder",
            NoPorts::Project => "no_project",
        }
    }

    pub fn text(self) -> &'static str {
        match self {
            NoPorts::Builder => "The Builder has no writer to replay with yet.",
            NoPorts::Project => "No project on this Mac has a checkout for that replay set.",
        }
    }
}

pub trait ReplayHost: Send + Sync {
    fn set_text(&self, name: &str) -> Option<String>;
    fn ports(&self, project: &str) -> Result<ReplayPorts, NoPorts>;
}

pub fn thread_spawn() -> Spawn {
    Arc::new(|job| {
        let _ = std::thread::Builder::new()
            .name("bots-replay".to_string())
            .spawn(job);
    })
}

pub struct BotsReplay {
    bots: Arc<BotsOps>,
    host: Arc<dyn ReplayHost>,
    store: Arc<ReplayStore>,
    busy: Arc<AtomicBool>,
    spawn: Spawn,
    clock: Arc<dyn Clock>,
    work: PathBuf,
    seq: AtomicU32,
}

struct Busy(Arc<AtomicBool>);

impl Drop for Busy {
    fn drop(&mut self) {
        self.0.store(false, Ordering::SeqCst);
    }
}

struct Job {
    host: Arc<dyn ReplayHost>,
    store: Arc<ReplayStore>,
    clock: Arc<dyn Clock>,
    work: PathBuf,
    set: ReplaySet,
    cases: Vec<ReplayCase>,
    run: ReplayRun,
}

impl Job {
    fn finish(mut self, state: RunState, reason: Option<&str>) {
        self.run.state = state;
        self.run.reason = reason.map(str::to_string);
        self.run.ended_ms = Some(self.clock.now_ms());
        self.store.save(&self.run);
    }

    fn execute(mut self) {
        let ports = match self.host.ports(&self.set.project) {
            Ok(ports) => ports,
            Err(missing) => return self.finish(RunState::Failed, Some(missing.reason())),
        };
        let dir = self.work.join(&self.run.id);
        let clear = |trees: &Option<PathBuf>| {
            if let Some(trees) = trees {
                let _ = std::fs::remove_dir_all(trees);
            }
        };
        clear(&ports.trees);
        for (n, case) in self.cases.clone().iter().enumerate() {
            let env = CaseEnv {
                dir: &dir.join(case.issue.to_string()),
                organization: &self.run.organization,
                set: &self.set,
                ports: &ports,
                clock: self.clock.clone(),
            };
            let result =
                std::panic::catch_unwind(AssertUnwindSafe(|| run_case(&env, case, n as u32 + 1)));
            let Ok(result) = result else {
                self.run.cases.push(panicked(case));
                self.store.save(&self.run);
                continue;
            };
            self.run.cases.push(result);
            self.store.save(&self.run);
        }
        let _ = std::fs::remove_dir_all(&dir);
        clear(&ports.trees);
        self.finish(RunState::Done, None);
    }
}

fn panicked(case: &ReplayCase) -> CaseResult {
    CaseResult {
        issue: case.issue,
        title: case.title.clone(),
        kind: case.kind,
        outcome: "failed".to_string(),
        state: String::new(),
        detail: Some("panic".to_string()),
        gates: notchling_work::bots::replay::Gates::failed(),
        files: 0,
        lines: 0,
        size: String::new(),
        fix_files: case.fix_files,
        fix_lines: case.fix_lines,
        verdict: "none".to_string(),
        rounds: 0,
        units: 0.0,
        tokens: 0,
        blocked: Vec::new(),
        ms: 0,
        passed: false,
    }
}

fn set_error(e: SetError) -> ApiError {
    bad(&e.text()).with_reason(e.reason())
}

fn items_of(args: &Value) -> Result<Vec<String>, ApiError> {
    match args.get("items") {
        None | Some(Value::Null) => Ok(Vec::new()),
        Some(Value::Array(list)) => list
            .iter()
            .map(|v| match v {
                Value::String(s) => Ok(s.clone()),
                Value::Number(n) => Ok(n.to_string()),
                _ => Err(bad(REPLAY_USAGE)),
            })
            .collect(),
        Some(_) => Err(bad(REPLAY_USAGE)),
    }
}

impl BotsReplay {
    pub fn new(
        bots: Arc<BotsOps>,
        host: Arc<dyn ReplayHost>,
        data_dir: &std::path::Path,
        spawn: Spawn,
        clock: Arc<dyn Clock>,
    ) -> Arc<BotsReplay> {
        let store = Arc::new(ReplayStore::new(data_dir));
        store.close_stale(clock.now_ms());
        Arc::new(BotsReplay {
            bots,
            host,
            store,
            busy: Arc::new(AtomicBool::new(false)),
            spawn,
            clock,
            work: data_dir.join("bots").join("replays").join("work"),
            seq: AtomicU32::new(0),
        })
    }

    fn load(&self, args: &Value) -> Result<(ReplaySet, Vec<ReplayCase>), ApiError> {
        let name = args
            .get("set")
            .and_then(Value::as_str)
            .filter(|n| valid_name(n))
            .ok_or_else(|| set_error(SetError::Name))?;
        let text = self
            .host
            .set_text(name)
            .ok_or_else(|| bad("There is no such replay set.").with_reason("no_set"))?;
        let set = ReplaySet::parse(&text).map_err(set_error)?;
        if set.set != name {
            return Err(set_error(SetError::Name));
        }
        let cases = set.pick(&items_of(args)?).map_err(set_error)?;
        Ok((set, cases))
    }

    fn organization_of(&self, project: &str) -> String {
        self.bots
            .store
            .list_instances(Some(project), None)
            .ok()
            .and_then(|all| all.into_iter().next())
            .map(|i| i.organization)
            .unwrap_or_default()
    }

    fn replay(&self, caller: &Caller, args: &Value) -> Result<Value, ApiError> {
        self.bots.gate()?;
        let (set, cases) = self.load(args)?;
        self.bots.visible(caller, &set.project)?;
        if let Err(missing) = self.host.ports(&set.project) {
            return Err(refuse(missing.text(), missing.reason()));
        }
        if caller.tier == Tier::App {
            return self.start(set, cases);
        }
        self.card(caller, &set, &cases, args)
    }

    fn card(
        &self,
        caller: &Caller,
        set: &ReplaySet,
        cases: &[ReplayCase],
        args: &Value,
    ) -> Result<Value, ApiError> {
        let who = self.bots.consent.who(caller);
        let session = session_of(&who)?;
        let items: Vec<u64> = cases.iter().map(|c| c.issue).collect();
        let apply_args = json!({"set": set.set, "items": items});
        let digest = sha256_hex(apply_args.to_string().as_bytes());
        let card = Card {
            op: ops::BOTS_REPLAY,
            action: BotChangeAction::Replay,
            target: format!("replay:{}", set.set),
            key: format!("replay:{}:{digest}", set.set),
            request: json!({"op": ops::BOTS_REPLAY, "action": BotChangeAction::Replay,
                "digest": digest}),
            change: json!({"action": BotChangeAction::Replay, "set": set.set,
                "project": set.project, "items": items,
                "apply": {"op": ops::BOTS_REPLAY, "args": apply_args}}),
            facts: json!([fact(
                BotChangeAction::Replay.line(),
                json!({"set": set.set, "count": cases.len()})
            )]),
            expires_in_ms: None,
            args,
        };
        if !dry_run(args)
            && !self
                .bots
                .store
                .take_quota(
                    &format!("session:{session}"),
                    "replay",
                    GRANTS_PER_DAY,
                    self.bots.now(),
                )
                .map_err(store_error)?
        {
            return Err(refuse("That is enough replay requests for today.", "cap")
                .with_field("capPerDay", json!(GRANTS_PER_DAY)));
        }
        self.bots.open_card(caller, card)
    }

    fn start(&self, set: ReplaySet, cases: Vec<ReplayCase>) -> Result<Value, ApiError> {
        if self.busy.swap(true, Ordering::SeqCst) {
            return Err(refuse("A replay is running. Wait for it to end.", "busy"));
        }
        let guard = Busy(self.busy.clone());
        let now = self.clock.now_ms();
        let n = self.seq.fetch_add(1, Ordering::SeqCst);
        let run = ReplayRun {
            id: format!("r-{now}-{n}"),
            set: set.set.clone(),
            project: set.project.clone(),
            organization: self.organization_of(&set.project),
            state: RunState::Running,
            started_ms: now,
            ended_ms: None,
            total: cases.len() as u32,
            cases: Vec::new(),
            transport_calls: 0,
            reason: None,
        };
        if !self.store.save(&run) {
            return Err(ApiError::internal("The replay could not be saved."));
        }
        let shown = run.summary();
        let job = Job {
            host: self.host.clone(),
            store: self.store.clone(),
            clock: self.clock.clone(),
            work: self.work.clone(),
            set,
            cases,
            run,
        };
        (self.spawn)(Box::new(move || {
            let _busy = guard;
            let store = job.store.clone();
            let mut mark = job.run.clone();
            let ran = std::panic::catch_unwind(AssertUnwindSafe(|| job.execute()));
            if ran.is_err() {
                if let Some(saved) = store.get(&mark.id) {
                    mark = saved;
                }
                mark.state = RunState::Failed;
                mark.reason = Some("panic".to_string());
                store.save(&mark);
            }
        }));
        Ok(shown)
    }

    fn replays(&self, caller: &Caller, args: &Value) -> Result<Value, ApiError> {
        let org = self.bots.org_of(caller);
        let sees = |run: &ReplayRun| {
            org.as_deref()
                .is_none_or(|o| same_org(&run.organization, o))
        };
        match args.get("id") {
            None | Some(Value::Null) => {
                let runs: Vec<Value> = self
                    .store
                    .list()
                    .iter()
                    .filter(|r| sees(r))
                    .map(ReplayRun::summary)
                    .collect();
                Ok(json!({"replays": runs}))
            }
            Some(Value::String(id)) => self
                .store
                .get(id)
                .filter(|r| sees(r))
                .map(|r| r.full())
                .ok_or_else(|| bad("There is no such replay.").with_reason("no_replay")),
            Some(_) => Err(bad(REPLAYS_USAGE)),
        }
    }
}

impl OpGroup for BotsReplay {
    fn spec(&self, op: &str) -> Option<OpSpec> {
        match op {
            ops::BOTS_REPLAY => Some(OpSpec::AGENT_ACTS),
            ops::BOTS_REPLAYS => Some(OpSpec::AGENT_READ),
            _ => None,
        }
    }

    fn call(&self, caller: &Caller, op: &str, args: &Value) -> Result<Value, ApiError> {
        match op {
            ops::BOTS_REPLAY => self.replay(caller, args),
            ops::BOTS_REPLAYS => self.replays(caller, args),
            other => Err(ApiError::internal(format!("{other} has no handler"))),
        }
    }
}

#[cfg(test)]
#[path = "replay_tests.rs"]
pub(crate) mod tests;
