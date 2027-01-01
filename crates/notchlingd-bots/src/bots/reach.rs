use std::collections::{HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, Weak};
use std::time::{Duration, Instant};

use notchling_engine::text::unseen;
use notchling_local_api::{ApiError, ErrorCode};
use notchling_work::bots::marks::MarkKind;
use notchling_work::bots::personal::brain::Choice;
use notchling_work::bots::personal::media::given::files_of;
use notchling_work::bots::personal::media::store::{MediaStore, Put};
use notchling_work::bots::personal::media::{from_base64, to_base64, MediaError, Origin, Trust};
use notchling_work::bots::personal::reach::{
    bucket, ends, event_json, event_of, first_within, load_notes, made_files, notes_path,
    save_notes, staged_path, take_home, to_stage, Kept, Member, NoteFile, Notes, Outbox, Staged,
    KEEP_MS, MAX_STAGED_BYTES,
};
use notchling_work::bots::personal::taint::RunMarks;
use notchling_work::bots::personal::turns::{BrainEvent, BrainRun, RunGuard, Spawner, TurnRequest};
use notchling_work::bots::personal::BotHome;
use notchling_work::bots::BotStore;
use serde_json::{json, Value};

use crate::bots_checks::{of_organization, organized, Fleet, NodeChecks, Unmatched};
use crate::bots_personal_brain::ACTIVE_ACCOUNT;
use crate::bots_personal_ops::with_media_lock;
use crate::cluster_workspace::{
    MemberCalls, NODE_BOT_ACK, NODE_BOT_FILE, NODE_BOT_OUTBOX, NODE_BOT_START, NODE_BOT_STATUS,
    NODE_BOT_STOP,
};
use crate::switches::SwitchFlag;
use notchling_engine::machines::registry::RegistryFiles;

const MAX_STAGED: usize = 512;
const LOST_AFTER: u32 = 20;
const MAX_DROPPED: usize = 32;
pub(crate) const FILE_WITHIN: Duration = Duration::from_secs(600);

#[path = "reach_marks.rs"]
mod marks;
pub(crate) use marks::MARKS_UNKNOWN;
use marks::{Teller, Told, TIMED_OUT};

static MEMBER_BRAIN: Mutex<Option<Weak<dyn Spawner>>> = Mutex::new(None);
static MEMBER_GATE: Mutex<Option<Arc<dyn MemberGate>>> = Mutex::new(None);

pub fn set_member_brain(brain: Option<Weak<dyn Spawner>>) {
    *lock(&MEMBER_BRAIN) = brain;
}

pub fn member_brain() -> Option<Arc<dyn Spawner>> {
    lock(&MEMBER_BRAIN)
        .clone()
        .and_then(|brain| brain.upgrade())
}

pub fn set_member_gate(gate: Option<Arc<dyn MemberGate>>) {
    *lock(&MEMBER_GATE) = gate;
}

pub fn member_gate() -> Option<Arc<dyn MemberGate>> {
    lock(&MEMBER_GATE).clone()
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

fn bad(reason: &'static str) -> ApiError {
    ApiError::bad_request("This bot run request is not valid.").with_reason(reason)
}

fn refused(reason: &'static str) -> ApiError {
    ApiError::new(
        ErrorCode::Forbidden,
        "This machine does not run bots for that organization.",
    )
    .with_reason(reason)
}

fn now_ms() -> i64 {
    crate::acting_ops::now_ms()
}

pub trait MemberGate: Send + Sync {
    fn check(&self, organization: &str, caller: &str) -> Result<(), &'static str>;
}

pub(crate) fn member_allows(on: bool, status: &Value, caller: &str) -> Result<(), &'static str> {
    if !on {
        return Err("bots_off");
    }
    let me = status["me"].as_str().ok_or("no_machine")?;
    let ids: Vec<&str> = status["members"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|m| m["id"].as_str())
        .collect();
    if !ids.contains(&me) || !ids.contains(&caller) {
        return Err("not_member");
    }
    Ok(())
}

pub fn status_of(node: &Weak<crate::cluster_node::ClusterNode>) -> Value {
    node.upgrade()
        .map_or_else(|| json!({"me": null, "members": []}), |node| node.status())
}

pub(crate) type ClusterStatus = Arc<dyn Fn() -> Value + Send + Sync>;

pub struct ClusterGate {
    pub cluster: ClusterStatus,
    pub registry: RegistryFiles,
    pub switch: Weak<SwitchFlag>,
}

impl MemberGate for ClusterGate {
    fn check(&self, organization: &str, caller: &str) -> Result<(), &'static str> {
        if !self.switch.upgrade().is_some_and(|switch| switch.is_on()) {
            return Err("bots_off");
        }
        let status = of_organization(
            organized((self.cluster)(), &self.registry.all(), Unmatched::Inferred),
            organization,
        );
        member_allows(true, &status, caller)
    }
}

pub trait Reach: Send + Sync {
    fn members(&self, organization: &str) -> Vec<Member>;
    fn spawner(&self, organization: &str, node: &str, limit: Duration) -> Arc<dyn Spawner>;
    fn fleet(&self) -> Arc<dyn Fleet>;
}

pub(crate) fn members_of(status: &Value, marked: &[String]) -> Vec<Member> {
    status["members"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|m| {
            let id = m["id"].as_str()?;
            Some(Member {
                id: id.to_string(),
                online: m["online"] == json!(true) && m["state"] == "active",
                home: status["me"].as_str() == Some(id),
                marked: marked.iter().any(|n| n == id),
            })
        })
        .collect()
}

pub struct ClusterReach {
    checks: Arc<NodeChecks>,
    store: Arc<BotStore>,
    data: PathBuf,
}

impl ClusterReach {
    pub fn new(checks: Arc<NodeChecks>, store: Arc<BotStore>, data: PathBuf) -> Self {
        Self {
            checks,
            store,
            data,
        }
    }
}

impl Reach for ClusterReach {
    fn members(&self, organization: &str) -> Vec<Member> {
        let marked: Vec<String> = self
            .store
            .marks(organization)
            .unwrap_or_default()
            .into_iter()
            .filter(|m| m.kind == MarkKind::Model)
            .map(|m| m.node)
            .collect();
        members_of(&self.checks.status(organization), &marked)
    }

    fn spawner(&self, organization: &str, node: &str, limit: Duration) -> Arc<dyn Spawner> {
        Arc::new(
            NodeSpawner::new(self.checks.fleet(), node, organization, self.data.clone())
                .with_limit(limit),
        )
    }

    fn fleet(&self) -> Arc<dyn Fleet> {
        self.checks.fleet()
    }
}

#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct Listed {
    pub(crate) files: Vec<Kept>,
    pub(crate) dropped: Vec<String>,
}

fn whose(organization: &str, bot: &str) -> Value {
    json!({"organization": organization, "bot": bot})
}

pub(crate) fn outbox_via(
    fleet: &dyn Fleet,
    node: &str,
    (organization, bot): (&str, &str),
) -> Result<Listed, &'static str> {
    let reply = fleet
        .call(node, NODE_BOT_OUTBOX, whose(organization, bot))
        .map_err(|_| "unreachable")?;
    let files: Vec<Kept> =
        serde_json::from_value(reply["files"].clone()).map_err(|_| "bad_files")?;
    let dropped = reply["dropped"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .filter(|n| !n.is_empty() && n.len() <= 128 && !n.chars().any(unseen))
        .take(MAX_DROPPED)
        .map(str::to_string)
        .collect();
    let files = first_within(files)?
        .into_iter()
        .map(|kept| Kept {
            name: shown_name(&kept.name),
            ..kept
        })
        .collect();
    Ok(Listed { files, dropped })
}

pub(crate) fn shown_name(name: &str) -> String {
    name.chars()
        .map(|c| if unseen(c) { '_' } else { c })
        .collect()
}

pub(crate) fn chunk_via(
    fleet: &dyn Fleet,
    node: &str,
    (organization, bot): (&str, &str),
    sha: &str,
    from: u64,
) -> Result<Vec<u8>, &'static str> {
    let mut args = whose(organization, bot);
    args["sha"] = json!(sha);
    args["from"] = json!(from);
    let reply = fleet
        .call(node, NODE_BOT_FILE, args)
        .map_err(|_| "unreachable")?;
    reply["data"]
        .as_str()
        .and_then(from_base64)
        .ok_or("bad_files")
}

pub(crate) fn ack_via(fleet: &dyn Fleet, node: &str, (organization, bot): (&str, &str), sha: &str) {
    let mut args = whose(organization, bot);
    args["sha"] = json!(sha);
    let _ = fleet.call(node, NODE_BOT_ACK, args);
}

pub(crate) struct NodeSpawner {
    fleet: Arc<dyn Fleet>,
    node: String,
    organization: String,
    data: PathBuf,
    poll: Duration,
    limit: Duration,
    live: Arc<Mutex<HashMap<PathBuf, String>>>,
}

impl NodeSpawner {
    pub(crate) fn new(
        fleet: Arc<dyn Fleet>,
        node: &str,
        organization: &str,
        data: PathBuf,
    ) -> Self {
        Self {
            fleet,
            node: node.to_string(),
            organization: organization.to_string(),
            data,
            poll: Duration::from_millis(500),
            limit: Duration::from_secs(crate::bots_personal_brain::TURN_TIMEOUT_SECS),
            live: Arc::new(Mutex::new(HashMap::new())),
        }
    }

    pub(crate) fn with_limit(mut self, limit: Duration) -> Self {
        self.limit = limit;
        self
    }

    #[cfg(test)]
    pub(crate) fn with_poll(mut self, poll: Duration) -> Self {
        self.poll = poll;
        self
    }
}

pub(crate) fn new_job_id(me: &str) -> String {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let me: String = me
        .chars()
        .filter(char::is_ascii_alphanumeric)
        .take(16)
        .collect();
    format!(
        "r{me}-{}-{}-{}",
        now_ms(),
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    )
}

fn valid_job(job: &str) -> bool {
    !job.is_empty()
        && job.len() <= 64
        && job.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
        && !job.starts_with('-')
}

fn plain_pick(pick: Option<&Choice>) -> Option<Choice> {
    pick.map(|choice| Choice {
        account: ACTIVE_ACCOUNT.to_string(),
        ..choice.clone()
    })
}

impl Spawner for NodeSpawner {
    fn start(&self, req: &TurnRequest<'_>) -> Result<Box<dyn BrainRun>, String> {
        marks::known_by(self.fleet.as_ref(), &self.node, req)?;
        let home = BotHome::new(&self.data, &self.organization, req.bot)
            .map_err(|_| "bad_bot".to_string())?;
        let mut own = home.pinned().map_err(|e| e.to_string())?;
        own.extend(files_of(&home, req.guard.turn).map_err(|e| e.to_string())?);
        let files: Vec<Value> = to_stage(own)
            .map_err(str::to_string)?
            .into_iter()
            .map(|(path, bytes)| json!({"path": path, "data": to_base64(&bytes)}))
            .collect();
        let asked = new_job_id(self.fleet.status()["me"].as_str().unwrap_or_default());
        let reply = self
            .fleet
            .call(
                &self.node,
                NODE_BOT_START,
                json!({"organization": self.organization, "bot": req.bot, "job": asked,
                    "prompt": req.prompt, "resume": req.resume, "configHash": req.config_hash,
                    "pick": plain_pick(req.pick), "owner": req.owner, "files": files,
                    "marks": req.guard.marks}),
            )
            .map_err(
                |e| match e.data.as_ref().and_then(|d| d["reason"].as_str()) {
                    Some(reason) => reason.to_string(),
                    None => {
                        let _ = self
                            .fleet
                            .call(&self.node, NODE_BOT_STOP, json!({"job": asked}));
                        "unreachable".to_string()
                    }
                },
            )?;
        let job = reply["job"]
            .as_str()
            .ok_or_else(|| "no_job".to_string())?
            .to_string();
        lock(&self.live).insert(req.home.to_path_buf(), job.clone());
        Ok(Box::new(RemoteRun {
            fleet: self.fleet.clone(),
            node: self.node.clone(),
            job,
            from: 0,
            queue: VecDeque::new(),
            teller: Teller::new(req.pick, req.guard.marks),
            done: false,
            misses: 0,
            poll: self.poll,
            deadline: Instant::now() + self.limit,
            live: (self.live.clone(), req.home.to_path_buf()),
        }))
    }

    fn stop(&self, home: &Path) -> bool {
        let Some(job) = lock(&self.live).remove(home) else {
            return false;
        };
        self.fleet
            .call(&self.node, NODE_BOT_STOP, json!({"job": job}))
            .is_ok()
    }
}

type Live = (Arc<Mutex<HashMap<PathBuf, String>>>, PathBuf);

struct RemoteRun {
    fleet: Arc<dyn Fleet>,
    node: String,
    job: String,
    from: usize,
    queue: VecDeque<BrainEvent>,
    teller: Teller,
    done: bool,
    misses: u32,
    poll: Duration,
    deadline: Instant,
    live: Live,
}

impl RemoteRun {
    fn end(&mut self) {
        self.done = true;
        let (live, home) = &self.live;
        let mut live = lock(live);
        if live.get(home) == Some(&self.job) {
            live.remove(home);
        }
    }
}

impl BrainRun for RemoteRun {
    fn next(&mut self) -> Option<BrainEvent> {
        loop {
            if let Some(event) = self.queue.pop_front() {
                match self.teller.hear(&event) {
                    Told::Pass => {}
                    Told::Skip => continue,
                    Told::First(marks) => {
                        self.queue.push_front(event);
                        return Some(BrainEvent::Marks(marks));
                    }
                }
                if ends(&event) {
                    self.end();
                    self.queue.clear();
                }
                return Some(event);
            }
            if self.done {
                return None;
            }
            if Instant::now() >= self.deadline {
                let _ = self
                    .fleet
                    .call(&self.node, NODE_BOT_STOP, json!({"job": self.job}));
                self.end();
                return Some(BrainEvent::Lost);
            }
            match self.fleet.call(
                &self.node,
                NODE_BOT_STATUS,
                json!({"job": self.job, "from": self.from}),
            ) {
                Ok(reply) => {
                    self.misses = 0;
                    let events = reply["events"].as_array().cloned().unwrap_or_default();
                    self.from += events.len();
                    self.queue.extend(events.iter().filter_map(event_of));
                    if reply["done"] == json!(true) && self.queue.is_empty() {
                        self.end();
                        return Some(BrainEvent::Lost);
                    }
                    if events.is_empty() {
                        std::thread::sleep(self.poll);
                    }
                }
                Err(_) => {
                    self.misses += 1;
                    if self.misses >= LOST_AFTER {
                        self.end();
                        return Some(BrainEvent::Lost);
                    }
                    std::thread::sleep(self.poll);
                }
            }
        }
    }
}

pub(crate) struct Homecoming {
    pub(crate) fleet: Arc<dyn Fleet>,
    pub(crate) data: PathBuf,
    pub(crate) node: String,
    pub(crate) within: Duration,
    pub(crate) max_gb: Option<u64>,
}

#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct Brought {
    pub(crate) ids: Vec<String>,
    pub(crate) failed: usize,
    pub(crate) left: bool,
}

static BRINGING: Mutex<Option<HashSet<PathBuf>>> = Mutex::new(None);

struct Bringing(PathBuf);

impl Bringing {
    fn take(home: &Path) -> Option<Bringing> {
        let mut held = lock(&BRINGING);
        held.get_or_insert_with(HashSet::new)
            .insert(home.to_path_buf())
            .then(|| Bringing(home.to_path_buf()))
    }
}

impl Drop for Bringing {
    fn drop(&mut self) {
        if let Some(held) = lock(&BRINGING).as_mut() {
            held.remove(&self.0);
        }
    }
}

fn store_reason(e: &MediaError) -> &'static str {
    match e {
        MediaError::TooLarge { .. } => "too_large",
        MediaError::Full => "full",
        MediaError::Executable | MediaError::UnknownType | MediaError::TypeMismatch { .. } => {
            "refused"
        }
        MediaError::Corrupt => "corrupt",
        _ => "failed",
    }
}

impl Homecoming {
    pub(crate) fn bring(
        &self,
        home: &BotHome,
        run: &str,
        now: i64,
    ) -> Result<Brought, &'static str> {
        let Some(_held) = Bringing::take(home.root()) else {
            return Ok(Brought {
                left: true,
                ..Brought::default()
            });
        };
        let path = notes_path(&self.data, home.organization(), home.bot());
        let mut notes = load_notes(&path);
        let got = self.bring_into(home, run, now, &mut notes);
        match &got {
            Ok(brought) if !brought.left => notes.settle(),
            _ => notes.owe(&self.node, now),
        }
        notes.prune(now);
        let _ = save_notes(&path, &notes);
        got
    }

    fn bring_into(
        &self,
        home: &BotHome,
        run: &str,
        now: i64,
        notes: &mut Notes,
    ) -> Result<Brought, &'static str> {
        let whose = (home.organization(), home.bot());
        let listed = outbox_via(self.fleet.as_ref(), &self.node, whose)?;
        if !listed.dropped.is_empty() {
            notes.dropped(&listed.dropped, &self.node, now);
        }
        let mut brought = Brought::default();
        for kept in listed.files {
            let deadline = Instant::now() + self.within;
            let Ok(bytes) = take_home(&kept, deadline, |from| {
                chunk_via(self.fleet.as_ref(), &self.node, whose, &kept.sha256, from)
            }) else {
                brought.left = true;
                break;
            };
            let stored = with_media_lock(|| {
                let mut store = MediaStore::for_bot(&self.data, home, self.max_gb);
                let mut put = Put::new(&bytes, Origin::Made, Trust::Bot, now);
                put.name = Some(&kept.name);
                put.private = kept.private.unwrap_or(true);
                put.provenance.run = Some(run.to_string());
                put.provenance.tool = Some(format!("machine:{}", self.node));
                store.put(put)
            });
            match stored {
                Ok(outcome) => {
                    brought.ids.push(outcome.item.id);
                    notes.stored(&kept.sha256);
                    ack_via(self.fleet.as_ref(), &self.node, whose, &kept.sha256);
                }
                Err(e) => {
                    let reason = store_reason(&e);
                    brought.failed += 1;
                    notes.failed(NoteFile {
                        name: kept.name.clone(),
                        sha256: kept.sha256.clone(),
                        reason: reason.to_string(),
                        node: self.node.clone(),
                        at_ms: now,
                    });
                    match reason {
                        "too_large" | "refused" => {
                            ack_via(self.fleet.as_ref(), &self.node, whose, &kept.sha256)
                        }
                        "full" => {
                            brought.left = true;
                            break;
                        }
                        _ => {}
                    }
                }
            }
        }
        Ok(brought)
    }
}

struct Job {
    events: Vec<Value>,
    done: bool,
    home: PathBuf,
    caller: String,
    bucket: String,
    stopped: Arc<AtomicBool>,
    finished_ms: Option<i64>,
    seen_done: bool,
}

pub(crate) type BrainSlot = Arc<dyn Fn() -> Option<Arc<dyn Spawner>> + Send + Sync>;
pub(crate) type GateSlot = Arc<dyn Fn() -> Option<Arc<dyn MemberGate>> + Send + Sync>;
type Jobs = Arc<Mutex<HashMap<String, Job>>>;

pub struct MemberRuns {
    root: PathBuf,
    brain: BrainSlot,
    gate: GateSlot,
    jobs: Jobs,
    next: AtomicU64,
    stopped_early: Mutex<VecDeque<(String, String, i64)>>,
}

const MAX_STOPPED_EARLY: usize = 256;

pub(crate) fn member_homes(root: &Path) -> PathBuf {
    root.join("homes")
}

static SWEPT_HOMES: Mutex<Option<HashSet<PathBuf>>> = Mutex::new(None);

fn sweep_homes_once(root: &Path) {
    let first = lock(&SWEPT_HOMES)
        .get_or_insert_with(HashSet::new)
        .insert(root.to_path_buf());
    if first {
        let _ = std::fs::remove_dir_all(member_homes(root));
    }
}

struct Finish {
    jobs: Jobs,
    id: String,
    home: PathBuf,
    marks: RunMarks,
    last: Option<Value>,
    ended: bool,
}

impl Drop for Finish {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.home);
        let last: Vec<Value> = match self.ended {
            true => self.last.take().into_iter().collect(),
            false => marks::crashed(self.marks).into(),
        };
        if let Some(entry) = lock(&self.jobs).get_mut(&self.id) {
            entry.events.extend(last);
            entry.done = true;
            entry.finished_ms = Some(now_ms());
        }
    }
}

impl MemberRuns {
    pub(crate) fn new(root: PathBuf, brain: BrainSlot, gate: GateSlot) -> Self {
        sweep_homes_once(&root);
        Self {
            root,
            brain,
            gate,
            jobs: Arc::new(Mutex::new(HashMap::new())),
            next: AtomicU64::new(0),
            stopped_early: Mutex::new(VecDeque::new()),
        }
    }

    fn stop_early(&self, job: &str, caller: &str, now: i64) {
        let mut early = lock(&self.stopped_early);
        early.retain(|(_, _, at)| now - at < KEEP_MS);
        if early.iter().any(|(j, c, _)| j == job && c == caller) {
            return;
        }
        early.push_back((job.to_string(), caller.to_string(), now));
        while early.len() > MAX_STOPPED_EARLY {
            early.pop_front();
        }
    }

    fn was_stopped(&self, job: &str, caller: &str) -> bool {
        lock(&self.stopped_early)
            .iter()
            .any(|(j, c, _)| j == job && c == caller)
    }

    pub fn real(root: PathBuf) -> Self {
        Self::new(root, Arc::new(member_brain), Arc::new(member_gate))
    }

    fn outbox(&self) -> Outbox {
        Outbox::new(self.root.join("outbox"))
    }

    fn allow(&self, organization: &str, caller: &str) -> Result<(), ApiError> {
        let gate = (self.gate)().ok_or_else(|| refused("no_machine"))?;
        gate.check(organization, caller).map_err(refused)
    }

    fn scope(&self, args: &Value, caller: &str) -> Result<String, ApiError> {
        let organization = args["organization"]
            .as_str()
            .ok_or_else(|| bad("bad_bot"))?;
        let bot = args["bot"].as_str().ok_or_else(|| bad("bad_bot"))?;
        if BotHome::new(&self.root, organization, bot).is_err() {
            return Err(bad("bad_bot"));
        }
        self.allow(organization, caller)?;
        Ok(bucket(organization, bot))
    }

    fn prune(&self, now: i64) {
        lock(&self.jobs).retain(|_, job| job.finished_ms.is_none_or(|at| now - at < KEEP_MS));
    }

    #[cfg(any(test, feature = "testkit"))]
    pub fn jobs(&self) -> usize {
        lock(&self.jobs).len()
    }

    pub(crate) fn call(&self, op: &str, args: &Value, caller: &str) -> Result<Value, ApiError> {
        self.prune(now_ms());
        match op {
            NODE_BOT_START => self.start(args, caller),
            NODE_BOT_STATUS if args["marks"] == json!(true) => Ok(json!({"marks": true})),
            NODE_BOT_STATUS => {
                let job = args["job"].as_str().ok_or_else(|| bad("bad_job"))?;
                let from = args["from"].as_u64().unwrap_or(0) as usize;
                let mut jobs = lock(&self.jobs);
                let entry = jobs
                    .get_mut(job)
                    .filter(|j| j.caller == caller)
                    .ok_or_else(|| bad("no_job"))?;
                let events = entry.events.get(from..).unwrap_or_default().to_vec();
                if entry.done {
                    entry.seen_done = true;
                }
                Ok(json!({"events": events, "done": entry.done}))
            }
            NODE_BOT_STOP => {
                let job = args["job"].as_str().ok_or_else(|| bad("bad_job"))?;
                let home = {
                    let jobs = lock(&self.jobs);
                    let Some(entry) = jobs.get(job).filter(|j| j.caller == caller) else {
                        if valid_job(job) && !jobs.contains_key(job) {
                            self.stop_early(job, caller, now_ms());
                        }
                        return Err(bad("no_job"));
                    };
                    entry.stopped.store(true, Ordering::SeqCst);
                    entry.home.clone()
                };
                let stopped = (self.brain)().is_some_and(|brain| brain.stop(&home));
                Ok(json!({"stopped": stopped}))
            }
            NODE_BOT_OUTBOX => {
                let run = self.scope(args, caller)?;
                let outbox = self.outbox();
                outbox.sweep(now_ms());
                Ok(json!({"files": outbox.waiting(&run), "dropped": outbox.take_dropped(&run)}))
            }
            NODE_BOT_FILE => {
                let run = self.scope(args, caller)?;
                let sha = args["sha"].as_str().ok_or_else(|| bad("bad_sha"))?;
                let from = args["from"].as_u64().ok_or_else(|| bad("bad_offset"))?;
                let bytes = self.outbox().chunk(&run, sha, from).map_err(bad)?;
                Ok(json!({"data": to_base64(&bytes)}))
            }
            NODE_BOT_ACK => {
                let run = self.scope(args, caller)?;
                let sha = args["sha"].as_str().ok_or_else(|| bad("bad_sha"))?;
                let outbox = self.outbox();
                let acked = outbox.ack(&run, sha);
                if outbox.list(&run).is_empty() {
                    lock(&self.jobs).retain(|_, j| j.bucket != run || !j.seen_done);
                }
                Ok(json!({"acked": acked}))
            }
            _ => Err(ApiError::internal("Unknown bot run operation.")),
        }
    }

    fn stage(home: &Path, files: &[Value]) -> Result<(), ApiError> {
        if files.len() > MAX_STAGED {
            return Err(bad("too_many_files"));
        }
        let mut total = 0u64;
        for file in files {
            let staged = file["path"]
                .as_str()
                .and_then(|p| staged_path(home, p))
                .ok_or_else(|| bad("bad_path"))?;
            let path = match staged {
                Staged::Dir(dir) => {
                    std::fs::create_dir_all(&dir).map_err(|e| ApiError::internal(e.to_string()))?;
                    continue;
                }
                Staged::File(path) => path,
            };
            let bytes = file["data"]
                .as_str()
                .and_then(from_base64)
                .ok_or_else(|| bad("bad_file"))?;
            total += bytes.len() as u64;
            if total > MAX_STAGED_BYTES {
                return Err(bad("too_big"));
            }
            if let Some(parent) = path.parent() {
                std::fs::create_dir_all(parent).map_err(|e| ApiError::internal(e.to_string()))?;
            }
            std::fs::write(&path, bytes).map_err(|e| ApiError::internal(e.to_string()))?;
        }
        std::fs::create_dir_all(home.join("work").join("out"))
            .map_err(|e| ApiError::internal(e.to_string()))
    }

    fn start(&self, args: &Value, caller: &str) -> Result<Value, ApiError> {
        let organization = args["organization"]
            .as_str()
            .ok_or_else(|| bad("bad_bot"))?;
        let bot = args["bot"].as_str().ok_or_else(|| bad("bad_bot"))?;
        if BotHome::new(&self.root, organization, bot).is_err() {
            return Err(bad("bad_bot"));
        }
        self.allow(organization, caller)?;
        let bucket = bucket(organization, bot);
        let prompt = args["prompt"]
            .as_str()
            .ok_or_else(|| bad("bad_prompt"))?
            .to_string();
        let config_hash = args["configHash"].as_str().unwrap_or_default().to_string();
        let resume = args["resume"].as_str().map(str::to_string);
        let pick: Option<Choice> = serde_json::from_value::<Choice>(args["pick"].clone())
            .ok()
            .and_then(|c| plain_pick(Some(&c)));
        let owner = args["owner"] == json!(true);
        let marks = marks::sent_with(args, pick.as_ref());
        let files = args["files"].as_array().cloned().unwrap_or_default();
        let brain = (self.brain)().ok_or_else(|| {
            ApiError::new(ErrorCode::Unavailable, "This machine has no bot brain.")
                .with_reason("no_brain")
        })?;
        let now = now_ms();
        let job = match args.get("job").and_then(Value::as_str) {
            Some(asked) if valid_job(asked) => asked.to_string(),
            Some(_) => return Err(bad("bad_job")),
            None => format!("b{now}-{}", self.next.fetch_add(1, Ordering::Relaxed)),
        };
        let home = member_homes(&self.root).join(&job);
        let out = home.join("work").join("out");
        let stopped = Arc::new(AtomicBool::new(false));
        {
            let mut jobs = lock(&self.jobs);
            if jobs.contains_key(&job) || self.was_stopped(&job, caller) {
                return Err(bad("bad_job"));
            }
            jobs.insert(
                job.clone(),
                Job {
                    events: Vec::new(),
                    done: false,
                    home: home.clone(),
                    caller: caller.to_string(),
                    bucket: bucket.clone(),
                    stopped: stopped.clone(),
                    finished_ms: None,
                    seen_done: false,
                },
            );
        }
        if let Err(e) = Self::stage(&home, &files) {
            let _ = std::fs::remove_dir_all(&home);
            lock(&self.jobs).remove(&job);
            return Err(e);
        }
        let jobs = self.jobs.clone();
        let outbox = self.outbox();
        let id = job.clone();
        let bot = bot.to_string();
        std::thread::spawn(move || {
            let mut finish = Finish {
                jobs: jobs.clone(),
                id: id.clone(),
                home: home.clone(),
                marks,
                last: None,
                ended: false,
            };
            let mut private = marks.private;
            let push = |event: Value| {
                if let Some(entry) = lock(&jobs).get_mut(&id) {
                    entry.events.push(event);
                }
            };
            let req = TurnRequest {
                bot: &bot,
                home: &home,
                prompt: &prompt,
                resume: resume.as_deref(),
                config_hash: &config_hash,
                pick: pick.as_ref(),
                owner,
                guard: RunGuard { turn: None, marks },
            };
            push(event_json(&BrainEvent::Marks(marks)));
            let started = if stopped.load(Ordering::SeqCst) {
                Err("stopped".to_string())
            } else {
                brain.start(&req)
            };
            match started {
                Ok(mut run) => {
                    if stopped.load(Ordering::SeqCst) {
                        brain.stop(&home);
                    }
                    while let Some(event) = run.next() {
                        private |= matches!(&event, BrainEvent::Marks(read) if read.private);
                        if ends(&event) {
                            finish.last = Some(event_json(&event));
                            break;
                        }
                        push(event_json(&event));
                    }
                }
                Err(reason) => {
                    if reason == TIMED_OUT {
                        let read = marks.and(RunMarks::OUTSIDE);
                        push(event_json(&BrainEvent::Marks(read)));
                    }
                    finish.last = Some(event_json(&BrainEvent::Failed { reason }));
                }
            }
            if !stopped.load(Ordering::SeqCst) {
                for made in made_files(&out) {
                    let _ = outbox.keep_file(&bucket, &made.name, &made.path, now_ms(), private);
                }
            }
            finish.ended = true;
        });
        Ok(json!({"job": job}))
    }
}

impl MemberCalls for MemberRuns {
    fn call(&self, op: &str, args: &Value, caller: &str) -> Result<Value, ApiError> {
        MemberRuns::call(self, op, args, caller)
    }
}

#[cfg(test)]
#[path = "reach_tests.rs"]
pub(crate) mod tests;

#[cfg(test)]
#[path = "reach_gone_tests.rs"]
mod gone_tests;

#[cfg(all(test, unix))]
#[path = "reach_marks_tests.rs"]
pub(crate) mod marks_tests;
