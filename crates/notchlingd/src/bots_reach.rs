use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};
use std::time::Duration;

use notchling_engine::bots::marks::MarkKind;
use notchling_engine::bots::personal::brain::Choice;
use notchling_engine::bots::personal::media::store::{MediaStore, Put};
use notchling_engine::bots::personal::media::{from_base64, to_base64, Origin, Trust};
use notchling_engine::bots::personal::reach::{
    bucket, ends, event_json, event_of, made_files, take_home, valid_run, Kept, Member, Outbox,
};
use notchling_engine::bots::personal::turns::{BrainEvent, BrainRun, Spawner, TurnRequest};
use notchling_engine::bots::personal::BotHome;
use notchling_engine::bots::BotStore;
use notchling_local_api::{ApiError, ErrorCode};
use serde_json::{json, Value};

use crate::bots_checks::{Fleet, NodeChecks};

pub(crate) const NODE_BOT_START: &str = "bots.run.start";
pub(crate) const NODE_BOT_STATUS: &str = "bots.run.status";
pub(crate) const NODE_BOT_STOP: &str = "bots.run.stop";
pub(crate) const NODE_BOT_OUTBOX: &str = "bots.run.outbox";
pub(crate) const NODE_BOT_FILE: &str = "bots.run.file";
pub(crate) const NODE_BOT_ACK: &str = "bots.run.ack";
const MAX_STAGED: usize = 512;
const LOST_AFTER: u32 = 20;

pub(crate) static MEMBER_BRAIN: OnceLock<Arc<dyn Spawner>> = OnceLock::new();

pub(crate) fn is_node_op(op: &str) -> bool {
    matches!(
        op,
        NODE_BOT_START
            | NODE_BOT_STATUS
            | NODE_BOT_STOP
            | NODE_BOT_OUTBOX
            | NODE_BOT_FILE
            | NODE_BOT_ACK
    )
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

fn bad(reason: &'static str) -> ApiError {
    ApiError::bad_request("This bot run request is not valid.").with_reason(reason)
}

fn now_ms() -> i64 {
    crate::acting_ops::now_ms()
}

pub(crate) trait Reach: Send + Sync {
    fn members(&self, organization: &str) -> Vec<Member>;
    fn spawner(&self, organization: &str, node: &str) -> Arc<dyn Spawner>;
    fn outbox(&self, node: &str, run: &str) -> Result<Vec<Kept>, &'static str>;
    fn chunk(&self, node: &str, run: &str, sha: &str, from: u64) -> Result<Vec<u8>, &'static str>;
    fn ack(&self, node: &str, run: &str, sha: &str);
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

pub(crate) struct ClusterReach {
    checks: Arc<NodeChecks>,
    store: Arc<BotStore>,
    data: PathBuf,
}

impl ClusterReach {
    pub(crate) fn new(checks: Arc<NodeChecks>, store: Arc<BotStore>, data: PathBuf) -> Self {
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

    fn spawner(&self, organization: &str, node: &str) -> Arc<dyn Spawner> {
        Arc::new(NodeSpawner::new(
            self.checks.fleet(),
            node,
            organization,
            self.data.clone(),
        ))
    }

    fn outbox(&self, node: &str, run: &str) -> Result<Vec<Kept>, &'static str> {
        outbox_via(self.checks.fleet().as_ref(), node, run)
    }

    fn chunk(&self, node: &str, run: &str, sha: &str, from: u64) -> Result<Vec<u8>, &'static str> {
        chunk_via(self.checks.fleet().as_ref(), node, run, sha, from)
    }

    fn ack(&self, node: &str, run: &str, sha: &str) {
        let _ = self
            .checks
            .fleet()
            .call(node, NODE_BOT_ACK, json!({"run": run, "sha": sha}));
    }
}

pub(crate) fn outbox_via(
    fleet: &dyn Fleet,
    node: &str,
    run: &str,
) -> Result<Vec<Kept>, &'static str> {
    let reply = fleet
        .call(node, NODE_BOT_OUTBOX, json!({"run": run}))
        .map_err(|_| "unreachable")?;
    serde_json::from_value(reply["files"].clone()).map_err(|_| "bad_files")
}

pub(crate) fn chunk_via(
    fleet: &dyn Fleet,
    node: &str,
    run: &str,
    sha: &str,
    from: u64,
) -> Result<Vec<u8>, &'static str> {
    let reply = fleet
        .call(
            node,
            NODE_BOT_FILE,
            json!({"run": run, "sha": sha, "from": from}),
        )
        .map_err(|_| "unreachable")?;
    reply["data"]
        .as_str()
        .and_then(from_base64)
        .ok_or("bad_files")
}

pub(crate) struct NodeSpawner {
    fleet: Arc<dyn Fleet>,
    node: String,
    organization: String,
    data: PathBuf,
    poll: Duration,
    live: Mutex<HashMap<PathBuf, String>>,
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
            live: Mutex::new(HashMap::new()),
        }
    }

    #[cfg(test)]
    pub(crate) fn with_poll(mut self, poll: Duration) -> Self {
        self.poll = poll;
        self
    }
}

impl Spawner for NodeSpawner {
    fn start(&self, req: &TurnRequest<'_>) -> Result<Box<dyn BrainRun>, String> {
        let home = BotHome::new(&self.data, &self.organization, req.bot)
            .map_err(|_| "bad_bot".to_string())?;
        let files: Vec<Value> = home
            .pinned()
            .map_err(|e| e.to_string())?
            .into_iter()
            .map(|(path, bytes)| json!({"path": path, "data": to_base64(&bytes)}))
            .collect();
        let reply = self
            .fleet
            .call(
                &self.node,
                NODE_BOT_START,
                json!({"organization": self.organization, "bot": req.bot,
                    "prompt": req.prompt, "resume": req.resume, "configHash": req.config_hash,
                    "pick": req.pick, "owner": req.owner, "files": files}),
            )
            .map_err(|e| e.to_string())?;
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
            done: false,
            misses: 0,
            poll: self.poll,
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

struct RemoteRun {
    fleet: Arc<dyn Fleet>,
    node: String,
    job: String,
    from: usize,
    queue: VecDeque<BrainEvent>,
    done: bool,
    misses: u32,
    poll: Duration,
}

impl BrainRun for RemoteRun {
    fn next(&mut self) -> Option<BrainEvent> {
        loop {
            if let Some(event) = self.queue.pop_front() {
                if ends(&event) {
                    self.done = true;
                    self.queue.clear();
                }
                return Some(event);
            }
            if self.done {
                return None;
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
                        self.done = true;
                        return Some(BrainEvent::Lost);
                    }
                    if events.is_empty() {
                        std::thread::sleep(self.poll);
                    }
                }
                Err(_) => {
                    self.misses += 1;
                    if self.misses >= LOST_AFTER {
                        self.done = true;
                        return Some(BrainEvent::Lost);
                    }
                    std::thread::sleep(self.poll);
                }
            }
        }
    }
}

pub(crate) struct Homecoming {
    pub(crate) reach: Arc<dyn Reach>,
    pub(crate) data: PathBuf,
    pub(crate) node: String,
}

impl Homecoming {
    pub(crate) fn bring(
        &self,
        home: &BotHome,
        run: &str,
        now: i64,
    ) -> Result<Vec<String>, &'static str> {
        let bucket = bucket(home.organization(), home.bot());
        let files = self.reach.outbox(&self.node, &bucket)?;
        let mut store = MediaStore::for_bot(&self.data, home, None);
        let mut ids = Vec::new();
        for kept in files {
            let bytes = take_home(&kept, |from| {
                self.reach.chunk(&self.node, &bucket, &kept.sha256, from)
            })?;
            let mut put = Put::new(&bytes, Origin::Made, Trust::Bot, now);
            put.name = Some(&kept.name);
            put.provenance.run = Some(run.to_string());
            put.provenance.tool = Some(format!("machine:{}", self.node));
            if let Ok(outcome) = store.put(put) {
                ids.push(outcome.item.id);
            }
            self.reach.ack(&self.node, &bucket, &kept.sha256);
        }
        Ok(ids)
    }
}

#[derive(Default)]
struct Job {
    events: Vec<Value>,
    done: bool,
    home: PathBuf,
}

pub(crate) type BrainSlot = Arc<dyn Fn() -> Option<Arc<dyn Spawner>> + Send + Sync>;

pub(crate) struct MemberRuns {
    root: PathBuf,
    brain: BrainSlot,
    jobs: Arc<Mutex<HashMap<String, Job>>>,
    next: AtomicU64,
}

impl MemberRuns {
    pub(crate) fn new(root: PathBuf, brain: BrainSlot) -> Self {
        Self {
            root,
            brain,
            jobs: Arc::new(Mutex::new(HashMap::new())),
            next: AtomicU64::new(0),
        }
    }

    pub(crate) fn real(root: PathBuf) -> Self {
        Self::new(root, Arc::new(|| MEMBER_BRAIN.get().cloned()))
    }

    fn outbox(&self) -> Outbox {
        Outbox::new(self.root.join("outbox"))
    }

    pub(crate) fn call(&self, op: &str, args: &Value) -> Result<Value, ApiError> {
        match op {
            NODE_BOT_START => self.start(args),
            NODE_BOT_STATUS => {
                let job = args["job"].as_str().ok_or_else(|| bad("bad_job"))?;
                let from = args["from"].as_u64().unwrap_or(0) as usize;
                let jobs = lock(&self.jobs);
                let entry = jobs.get(job).ok_or_else(|| bad("no_job"))?;
                let events = entry.events.get(from..).unwrap_or_default();
                Ok(json!({"events": events, "done": entry.done}))
            }
            NODE_BOT_STOP => {
                let job = args["job"].as_str().ok_or_else(|| bad("bad_job"))?;
                let home = lock(&self.jobs).get(job).map(|j| j.home.clone());
                let stopped = match (home, (self.brain)()) {
                    (Some(home), Some(brain)) => brain.stop(&home),
                    _ => false,
                };
                Ok(json!({"stopped": stopped}))
            }
            NODE_BOT_OUTBOX => {
                let run = run_of(args)?;
                let outbox = self.outbox();
                let dropped = outbox.sweep(now_ms());
                let dropped: Vec<&str> = dropped
                    .iter()
                    .filter(|(r, _)| r == run)
                    .map(|(_, k)| k.name.as_str())
                    .collect();
                Ok(json!({"files": outbox.list(run), "dropped": dropped}))
            }
            NODE_BOT_FILE => {
                let run = run_of(args)?;
                let sha = args["sha"].as_str().ok_or_else(|| bad("bad_sha"))?;
                let from = args["from"].as_u64().ok_or_else(|| bad("bad_offset"))?;
                let bytes = self.outbox().chunk(run, sha, from).map_err(bad)?;
                Ok(json!({"data": to_base64(&bytes)}))
            }
            NODE_BOT_ACK => {
                let run = run_of(args)?;
                let sha = args["sha"].as_str().ok_or_else(|| bad("bad_sha"))?;
                Ok(json!({"acked": self.outbox().ack(run, sha)}))
            }
            _ => Err(ApiError::internal("Unknown bot run operation.")),
        }
    }

    fn start(&self, args: &Value) -> Result<Value, ApiError> {
        let organization = args["organization"]
            .as_str()
            .ok_or_else(|| bad("bad_bot"))?;
        let bot = args["bot"].as_str().ok_or_else(|| bad("bad_bot"))?;
        let bucket = bucket(organization, bot);
        if !valid_run(&bucket) || BotHome::new(&self.root, organization, bot).is_err() {
            return Err(bad("bad_bot"));
        }
        let prompt = args["prompt"]
            .as_str()
            .ok_or_else(|| bad("bad_prompt"))?
            .to_string();
        let config_hash = args["configHash"].as_str().unwrap_or_default().to_string();
        let resume = args["resume"].as_str().map(str::to_string);
        let pick: Option<Choice> = serde_json::from_value(args["pick"].clone()).ok();
        let owner = args["owner"] == json!(true);
        let files = args["files"].as_array().cloned().unwrap_or_default();
        if files.len() > MAX_STAGED {
            return Err(bad("too_many_files"));
        }
        let brain = (self.brain)().ok_or_else(|| {
            ApiError::new(ErrorCode::Unavailable, "This machine has no bot brain.")
                .with_reason("no_brain")
        })?;
        let now = now_ms();
        let job = format!("b{now}-{}", self.next.fetch_add(1, Ordering::Relaxed));
        let home = self.root.join("homes").join(&job);
        for file in &files {
            let path = file["path"]
                .as_str()
                .and_then(|p| notchling_engine::bots::personal::reach::staged_path(&home, p))
                .ok_or_else(|| bad("bad_path"))?;
            let bytes = file["data"]
                .as_str()
                .and_then(from_base64)
                .ok_or_else(|| bad("bad_file"))?;
            if let Some(parent) = path.parent() {
                std::fs::create_dir_all(parent).map_err(|e| ApiError::internal(e.to_string()))?;
            }
            std::fs::write(&path, bytes).map_err(|e| ApiError::internal(e.to_string()))?;
        }
        let out = home.join("work").join("out");
        std::fs::create_dir_all(&out).map_err(|e| ApiError::internal(e.to_string()))?;
        lock(&self.jobs).insert(
            job.clone(),
            Job {
                home: home.clone(),
                ..Job::default()
            },
        );
        let jobs = self.jobs.clone();
        let outbox = self.outbox();
        let id = job.clone();
        let bot = bot.to_string();
        std::thread::spawn(move || {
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
            };
            let mut last = None;
            match brain.start(&req) {
                Ok(mut run) => {
                    while let Some(event) = run.next() {
                        let end = ends(&event);
                        if end {
                            last = Some(event_json(&event));
                            break;
                        }
                        push(event_json(&event));
                    }
                }
                Err(reason) => last = Some(event_json(&BrainEvent::Failed { reason })),
            }
            for (name, bytes) in made_files(&out) {
                let _ = outbox.keep(&bucket, &name, &bytes, now_ms());
            }
            let _ = std::fs::remove_dir_all(&home);
            if let Some(entry) = lock(&jobs).get_mut(&id) {
                if let Some(last) = last {
                    entry.events.push(last);
                }
                entry.done = true;
            }
        });
        Ok(json!({"job": job}))
    }
}

fn run_of(args: &Value) -> Result<&str, ApiError> {
    args["run"]
        .as_str()
        .filter(|r| valid_run(r))
        .ok_or_else(|| bad("bad_run"))
}

#[cfg(test)]
#[path = "bots_reach_tests.rs"]
pub(crate) mod tests;
