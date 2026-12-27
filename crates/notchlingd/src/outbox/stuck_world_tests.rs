use super::*;
use crate::control_stops::NotingLauncher;
use crate::outbox_courier::{ClaudeCourier, Courier};
use crate::outbox_runners::runner_facts;
use crate::outbox_testkit::{rig, FakeFiles, Meanwhile, Rig, IDLE};
use notchling_engine::control::{Command, Launcher};
use notchling_engine::outbox::{Facts, New, Tool, Tried, TryEnd, Why};
use notchling_engine::reply::keys::{ENTER, PASTE_END, PASTE_START};
use notchling_engine::transcript::agent::landed::landed;
use notchling_engine::transcript::sent::Seen;
use std::time::Duration;

pub(super) const FIRST: &str = "the first message";
pub(super) const SECOND: &str = "the second message";
pub(super) const EDITED: &str = "other words for it";
pub(super) const STEP_MS: i64 = 5_000;
pub(super) const TURN_AGAIN_MS: i64 = 15_000;

fn iso(ms: i64) -> String {
    notchling_engine::bridge::net::files::iso8601(ms)
}

pub(super) fn session_of(tool: Tool) -> &'static str {
    match tool {
        Tool::Claude => IDLE,
        Tool::Codex => "codex:0c0de001",
        Tool::Antigravity => "agy:0a9e0001",
        Tool::Notchling => SESSION,
    }
}

type Once = Mutex<Option<Box<dyn FnOnce() + Send>>>;
pub(super) type Said = Arc<Mutex<Option<Result<Value, String>>>>;

#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) enum Way {
    Remove,
    Edit,
    Hold,
    TakeBack,
}

pub(super) const WAYS: [Way; 4] = [Way::Remove, Way::Edit, Way::Hold, Way::TakeBack];

fn pulls(r: &Rig, tool: Tool) -> impl Fn(Way, &str) -> Result<Value, ApiError> + Send + 'static {
    let (outbox, acting) = (r.ops.clone(), r.acting.clone());
    let session = match tool {
        Tool::Claude => "job-idle",
        other => session_of(other),
    };
    move |way, id| {
        let args = match way {
            Way::Remove => json!({"id": id}),
            Way::Edit => json!({"id": id, "text": EDITED}),
            Way::Hold => json!({"id": id, "on": true}),
            Way::TakeBack => json!({"id": session}),
        };
        match way {
            Way::Remove => outbox.call(&app(), ops::OUTBOX_REMOVE, &args),
            Way::Edit => outbox.call(&app(), ops::OUTBOX_EDIT, &args),
            Way::Hold => outbox.call(&app(), ops::OUTBOX_HOLD, &args),
            Way::TakeBack => acting.call(&app(), ops::SESSION_TAKE_BACK, &args),
        }
    }
}

fn message(tool: Tool, text: &str) -> New {
    New {
        session: session_of(tool).into(),
        tool,
        text: text.into(),
        options: None,
        via: Via::Chat,
        clear_box: false,
    }
}

#[derive(Default)]
struct Told {
    handed: Vec<String>,
    ran: Vec<String>,
    first: String,
    overtaken: bool,
}

struct Model {
    store: Arc<OutboxStore>,
    told: Mutex<Told>,
}

impl Model {
    fn handed(&self, text: &str) {
        let mut told = self.told.lock().unwrap();
        let settled = match self.store.get(&told.first).unwrap() {
            Some(row) => row.state == State::Unsure && row.aside_ms.is_some(),
            None => true,
        };
        told.overtaken |= text.contains(SECOND) && !text.contains(FIRST) && !settled;
        told.handed.push(text.to_string());
    }

    fn ran(&self, text: &str) {
        self.told.lock().unwrap().ran.push(text.to_string());
    }
}

#[derive(Default)]
struct Life {
    path: PathBuf,
    read: usize,
    typed: String,
    queue: Vec<String>,
    busy: bool,
    pid: u32,
    cut_off: bool,
    ends_ms: Option<i64>,
}

struct Claude {
    files: Arc<FakeFiles>,
    clock: Arc<AtomicI64>,
    writes: Arc<Mutex<Vec<String>>>,
    model: Arc<Model>,
    life: Mutex<Life>,
    while_waking: Once,
    once_typed: Once,
}

fn happens(once: &Once) {
    let then = once.lock().unwrap().take();
    if let Some(then) = then {
        then();
    }
}

impl Claude {
    fn now(&self) -> i64 {
        self.clock.load(Ordering::SeqCst)
    }

    fn line(&self, life: &Life, mut line: Value) {
        line["timestamp"] = json!(iso(self.now()));
        line["sessionId"] = json!("idle");
        append(&life.path, &line);
    }

    fn status(&self, status: &str) {
        let mut statuses = self.files.statuses.lock().unwrap();
        statuses.insert(IDLE.into(), status.into());
    }

    fn working(&self, life: &mut Life, busy: bool) {
        life.busy = busy;
        self.status(if busy { "busy" } else { "idle" });
    }

    fn starts(&self, life: &mut Life) {
        life.pid += 1;
        let process = (life.pid, Some(self.now()));
        let mut processes = self.files.processes.lock().unwrap();
        processes.insert(IDLE.into(), process);
        drop(processes);
        self.says("working");
        let again = std::mem::take(&mut life.cut_off);
        life.ends_ms = again.then(|| self.now() + TURN_AGAIN_MS);
        self.working(life, again);
    }

    fn is_respawned(&self) {
        assert!(!self.runs(), "a second process on one conversation");
        happens(&self.while_waking);
        self.starts(&mut self.life.lock().unwrap());
    }

    fn ends_the_turn_it_ran_again(&self) {
        let mut life = self.life.lock().unwrap();
        if life.ends_ms.is_some_and(|at| at <= self.now()) {
            life.ends_ms = None;
            drop(life);
            self.ends_the_turn();
        }
    }

    fn says(&self, state: &str) {
        let mut states = self.files.states.lock().unwrap();
        states.insert(IDLE.into(), state.into());
    }

    fn runs(&self) -> bool {
        self.files.processes.lock().unwrap().contains_key(IDLE)
    }

    fn dies(&self, state: &str) {
        let mut life = self.life.lock().unwrap();
        self.files.processes.lock().unwrap().remove(IDLE);
        self.files.statuses.lock().unwrap().remove(IDLE);
        self.says(state);
        life.queue.clear();
        life.cut_off = std::mem::take(&mut life.busy);
        life.ends_ms = None;
    }

    fn reads(&self, life: &Life, text: &str) {
        let content = json!({"role": "user", "content": text});
        self.line(life, json!({"type": "user", "message": content}));
        self.model.ran(text);
    }

    fn takes_what_was_typed(&self) {
        let mut life = self.life.lock().unwrap();
        let new = self.writes.lock().unwrap()[life.read..].to_vec();
        life.read += new.len();
        let mut handed = false;
        for chunk in new {
            if chunk != ENTER {
                life.typed.push_str(&chunk);
                continue;
            }
            let typed = std::mem::take(&mut life.typed);
            let text = typed.replace(PASTE_START, "").replace(PASTE_END, "");
            let text = text.replace('\r', "\n");
            let own = [FIRST, SECOND, EDITED];
            if !own.iter().any(|own| text.contains(own)) {
                continue;
            }
            handed = true;
            self.model.handed(&text);
            if !self.runs() {
                continue;
            }
            if !life.busy {
                self.reads(&life, &text);
                continue;
            }
            let entry = json!({"type": "queue-operation", "operation": "enqueue", "content": text});
            self.line(&life, entry);
            life.queue.push(text);
        }
        drop(life);
        if handed {
            happens(&self.once_typed);
        }
    }

    fn dequeues(&self) -> Vec<String> {
        let mut life = self.life.lock().unwrap();
        let queue = std::mem::take(&mut life.queue);
        for _ in &queue {
            let taken = json!({"type": "queue-operation", "operation": "dequeue"});
            self.line(&life, taken);
        }
        queue
    }

    fn ends_the_turn(&self) {
        for text in self.dequeues() {
            self.reads(&self.life.lock().unwrap(), &text);
        }
        self.working(&mut self.life.lock().unwrap(), false);
    }
}

fn append(path: &std::path::Path, line: &Value) {
    use std::io::Write as _;
    let mut file = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
        .unwrap();
    writeln!(file, "{line}").unwrap();
}

#[derive(Default)]
struct Inside {
    path: PathBuf,
    queue: Vec<(String, String)>,
    left: Vec<String>,
}

struct Host {
    model: Arc<Model>,
    up: AtomicBool,
    attached: AtomicBool,
    busy: AtomicBool,
    inside: Mutex<Inside>,
}

impl Host {
    fn starts(&self) {
        self.up.store(true, Ordering::SeqCst);
        let mut inside = self.inside.lock().unwrap();
        for id in std::mem::take(&mut inside.left) {
            let gone = json!({"t": "dropped", "id": id, "reason": "host_gone"});
            append(&inside.path, &gone);
        }
    }

    fn dies(&self) {
        for flag in [&self.up, &self.attached, &self.busy] {
            flag.store(false, Ordering::SeqCst);
        }
        let mut inside = self.inside.lock().unwrap();
        let queue = std::mem::take(&mut inside.queue);
        inside.left.extend(queue.into_iter().map(|(id, _)| id));
    }

    fn ends_the_turn(&self) {
        let mut inside = self.inside.lock().unwrap();
        for (id, text) in std::mem::take(&mut inside.queue) {
            append(&inside.path, &json!({"t": "user", "outbox": id}));
            self.model.ran(&text);
        }
        self.busy.store(false, Ordering::SeqCst);
    }
}

impl Hosted for Host {
    fn known(&self, id: &str) -> bool {
        id == BARE
    }

    fn working(&self, id: &str) -> bool {
        self.open(id) && self.busy.load(Ordering::SeqCst)
    }

    fn open(&self, _id: &str) -> bool {
        self.attached.load(Ordering::SeqCst)
    }

    fn answers(&self, _id: &str) -> bool {
        self.up.load(Ordering::SeqCst)
    }

    fn prompt(&self, id: &str, text: &str, outbox: &str, _: Handoff) -> Result<Route, ApiError> {
        if !self.answers(id) {
            self.starts();
        }
        self.attached.store(true, Ordering::SeqCst);
        self.model.handed(text);
        let mut inside = self.inside.lock().unwrap();
        let mut line = json!({"t": "user", "id": outbox, "outbox": outbox});
        if self.busy.load(Ordering::SeqCst) {
            line["t"] = json!("queued");
            append(&inside.path, &line);
            inside.queue.push((outbox.to_string(), text.to_string()));
            return Ok(Route::Queue);
        }
        append(&inside.path, &line);
        self.model.ran(text);
        Ok(Route::Prompt)
    }

    fn take_back(&self, _id: &str, outbox: &str) -> Result<Back, ApiError> {
        let mut inside = self.inside.lock().unwrap();
        let Some(at) = inside.queue.iter().position(|(id, _)| id == outbox) else {
            let taken = landed(&inside.path.to_string_lossy(), outbox) == Landed::Taken;
            return Ok(if taken { Back::Delivered } else { Back::Absent });
        };
        inside.queue.remove(at);
        let line = json!({"t": "dropped", "id": outbox, "reason": "taken_back"});
        append(&inside.path, &line);
        Ok(Back::Taken)
    }

    fn landed(&self, _id: &str, outbox: &str) -> Landed {
        let inside = self.inside.lock().unwrap();
        landed(&inside.path.to_string_lossy(), outbox)
    }
}

struct Runner {
    model: Arc<Model>,
    down: AtomicBool,
}

impl Courier for Runner {
    fn facts(&self, _row: &Row, now_ms: i64) -> Facts {
        runner_facts(now_ms, false)
    }

    fn deliver(&self, row: &Row, _guarded: bool) -> (TryEnd, Tried, Option<String>) {
        let ran = !self.down.load(Ordering::SeqCst);
        let tried = Tried {
            pasted: ran,
            entered: ran,
        };
        if !ran {
            return (TryEnd::AttachFailed, tried, None);
        }
        self.model.handed(&row.text);
        self.model.ran(&row.text);
        (TryEnd::Ok, tried, None)
    }

    fn close(&self, _session: &str) {}

    fn verifies(&self) -> bool {
        false
    }
}

pub(super) struct Folder(PathBuf);

impl Folder {
    pub(super) fn new(tag: &str) -> Folder {
        let name = format!("notchling-stuck-{tag}-{}", std::process::id());
        let dir = std::env::temp_dir().join(name);
        std::fs::create_dir_all(&dir).unwrap();
        Folder(dir)
    }

    fn file(&self, name: &str) -> PathBuf {
        let path = self.0.join(name);
        append(&path, &json!({"type": "mode", "t": "open"}));
        path
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[derive(Debug, Clone, Copy)]
pub(super) enum StoppedBy {
    Client(ClientKind),
    Bot,
}

pub(super) struct World {
    pub(super) r: Rig,
    courier: Arc<ClaudeCourier>,
    model: Arc<Model>,
    claude: Arc<Claude>,
    host: Arc<Host>,
    runner: Arc<Runner>,
    pub(super) tool: Tool,
    pub(super) first: String,
    pub(super) second: String,
    postman: Postman,
}

impl World {
    pub(super) fn new(tool: Tool, folder: &Folder, name: &str) -> World {
        let r = rig();
        let model = Arc::new(Model {
            store: r.ops.store().clone(),
            told: Mutex::default(),
        });
        let path = folder.file(&format!("{name}.jsonl"));
        let life = Life {
            path: path.clone(),
            pid: 100,
            ..Life::default()
        };
        let claude = Arc::new(Claude {
            files: r.files.clone(),
            clock: r.clock.clone(),
            writes: r.writes.clone(),
            model: model.clone(),
            life: Mutex::new(life),
            while_waking: Once::default(),
            once_typed: Once::default(),
        });
        let shown = Some(path.to_string_lossy().into_owned());
        let mut rows = r.files.rows.lock().unwrap();
        rows.get_mut(IDLE).unwrap().transcript_path = shown;
        drop(rows);
        let host = Arc::new(Host {
            model: model.clone(),
            up: AtomicBool::new(true),
            attached: AtomicBool::new(true),
            busy: AtomicBool::default(),
            inside: Mutex::new(Inside {
                path,
                ..Inside::default()
            }),
        });
        let dynamic: Arc<dyn Hosted> = host.clone();
        link_notchling(&r.ops, &dynamic);
        let runner = Arc::new(Runner {
            model: model.clone(),
            down: AtomicBool::default(),
        });
        let courier = r.new_courier();
        let postman = daemon(&r, (&claude, &courier), &host, &runner).postman(session_of(tool));
        let mut world = World {
            r,
            courier,
            model,
            claude,
            host,
            runner,
            tool,
            first: String::new(),
            second: String::new(),
            postman,
        };
        world.first = world.insert(FIRST);
        world.model.told.lock().unwrap().first = world.first.clone();
        world
    }

    fn insert(&self, text: &str) -> String {
        let new = message(self.tool, text);
        self.r.ops.store().insert(&new, T0).unwrap().id
    }

    pub(super) fn sends_the_second(&mut self) {
        self.second = self.insert(SECOND);
    }

    pub(super) fn now(&self) -> i64 {
        self.r.clock.load(Ordering::SeqCst)
    }

    pub(super) fn at(&self, ms: i64) {
        self.r.clock.store(ms, Ordering::SeqCst);
    }

    pub(super) fn pass(&mut self) -> Next {
        self.claude.ends_the_turn_it_ran_again();
        let claude = self.claude.clone();
        *self.r.launched.during.lock().unwrap() = Some(Box::new(move || claude.is_respawned()));
        let next = self.postman.pass(self.now());
        self.claude.takes_what_was_typed();
        next
    }

    pub(super) fn row(&self, id: &str) -> Option<Row> {
        self.r.ops.store().get(id).unwrap()
    }

    pub(super) fn shows(&self, id: &str) -> Option<(State, Option<Why>)> {
        self.row(id).map(|row| (row.state, row.why))
    }

    pub(super) fn busy(&self, busy: bool) {
        let mut life = self.claude.life.lock().unwrap();
        self.claude.working(&mut life, busy);
        self.host.busy.store(busy, Ordering::SeqCst);
    }

    pub(super) fn status(&self, status: &str) {
        self.claude.status(status);
    }

    pub(super) fn ends_the_turn(&self) {
        match self.tool {
            Tool::Claude => self.claude.ends_the_turn(),
            Tool::Notchling => self.host.ends_the_turn(),
            Tool::Codex | Tool::Antigravity => {}
        }
    }

    pub(super) fn ends_the_turn_slowly(&mut self, between: impl FnOnce(&mut World)) {
        if self.tool != Tool::Claude {
            between(self);
            return self.ends_the_turn();
        }
        let taken = self.claude.dequeues();
        between(self);
        for text in taken {
            let life = self.claude.life.lock().unwrap();
            self.claude.reads(&life, &text);
        }
        self.busy(false);
    }

    pub(super) fn writes_a_lot(&self) {
        let life = self.claude.life.lock().unwrap();
        let long = match self.tool {
            Tool::Claude => 80_000,
            Tool::Notchling | Tool::Codex | Tool::Antigravity => 80,
        };
        for _ in 0..16 {
            let said = json!([{"type": "text", "text": "x".repeat(long)}]);
            let message = json!({"role": "assistant", "content": said});
            let line = json!({"type": "assistant", "message": message});
            self.claude.line(&life, line);
        }
    }

    pub(super) fn compacts(&self) {
        let life = self.claude.life.lock().unwrap();
        let summary = json!({"role": "user", "content": FIRST});
        for line in [
            json!({"type": "system", "subtype": "compact_boundary"}),
            json!({"type": "user", "isCompactSummary": true, "message": summary}),
        ] {
            self.claude.line(&life, line);
        }
    }

    pub(super) fn clock_steps(&self, by_ms: i64, start_moves: bool) {
        self.r.clock.fetch_add(by_ms, Ordering::SeqCst);
        let mut processes = self.r.files.processes.lock().unwrap();
        for (_, start) in processes.values_mut().filter(|_| start_moves) {
            *start = start.map(|ms| ms + by_ms);
        }
    }

    pub(super) fn counts_ticks(&self) {
        let pid = self.claude.life.lock().unwrap().pid;
        self.r.files.ticks.lock().unwrap().insert(pid, 7_421);
    }

    pub(super) fn session_dies(&self, state: &str) {
        match self.tool {
            Tool::Claude => self.claude.dies(state),
            Tool::Notchling => self.host.dies(),
            Tool::Codex | Tool::Antigravity => self.runner.down.store(true, Ordering::SeqCst),
        }
    }

    pub(super) fn is_stopped(&self, by: StoppedBy, state: &'static str) {
        let claude = self.claude.clone();
        *self.r.launched.during.lock().unwrap() = Some(Box::new(move || claude.dies(state)));
        let client = match by {
            StoppedBy::Client(client) => client,
            StoppedBy::Bot => {
                let runs = self.r.launched.clone();
                let launcher = NotingLauncher::new(self.r.acting.clone(), runs);
                let stop = Command::new(&["claude", "stop", IDLE]);
                launcher.run(&stop, Duration::from_secs(60)).unwrap();
                return;
            }
        };
        let caller = Caller { client, ..app() };
        let stop = json!({"id": "job-idle"});
        let done = self.r.acting.call(&caller, ops::SESSION_STOP, &stop);
        assert_eq!(done.unwrap(), json!({"stopped": true}));
    }

    pub(super) fn resumes_and_sends(&self, id: &str) -> Result<Value, ApiError> {
        let courier = self.courier.clone();
        let press = move |row: &Row, press| courier.resume(row, press);
        self.r.ops.set_resume(Arc::new(press));
        let claude = self.claude.clone();
        *self.r.launched.during.lock().unwrap() = Some(Box::new(move || claude.is_respawned()));
        let args = json!({"id": id, "resume": true});
        self.r.ops.call(&app(), ops::OUTBOX_RESEND, &args)
    }

    pub(super) fn session_comes_back(&self) {
        match self.tool {
            Tool::Claude if self.claude.runs() => {}
            Tool::Claude => self.claude.starts(&mut self.claude.life.lock().unwrap()),
            Tool::Notchling if self.host.answers(BARE) => {}
            Tool::Notchling => {
                self.host.starts();
                self.host.attached.store(true, Ordering::SeqCst);
            }
            Tool::Codex | Tool::Antigravity => self.runner.down.store(false, Ordering::SeqCst),
        }
    }

    pub(super) fn notchling_starts_again(&mut self) {
        self.host.attached.store(false, Ordering::SeqCst);
        self.r.ops.load(self.now());
        self.courier = self.r.new_courier();
        let claude = (&self.claude, &self.courier);
        let postmen = daemon(&self.r, claude, &self.host, &self.runner);
        self.postman = postmen.postman(session_of(self.tool));
    }

    pub(super) fn puts(&self, state: State, why: Option<Why>) {
        let (store, id) = (self.r.ops.store(), self.first.as_str());
        if why == Some(Why::Answer) {
            self.model.ran(FIRST);
        }
        let take = || {
            store.take(id, T0).unwrap().unwrap();
            store.set_seen(id, Seen::default()).unwrap();
        };
        let from = match state {
            State::Queued => return,
            State::Sending => return take(),
            State::Waiting => State::Queued,
            State::InQueue | State::Unsure | State::Box | State::Stopped | State::Gone => {
                take();
                State::Sending
            }
        };
        let moved = match why {
            Some(Why::TakenBack) => store.take_back(id, T0),
            why => store.set_state(id, &[from], state, why, None, T0),
        };
        assert!(moved.unwrap());
    }

    pub(super) fn forgets_who_held_it(&self) {
        let store = self.r.ops.store();
        store.run_sql_for_tests("UPDATE outbox SET held_by = NULL");
    }

    pub(super) fn ran(&self, text: &str) -> usize {
        let told = self.model.told.lock().unwrap();
        told.ran.iter().filter(|ran| ran.contains(text)).count()
    }

    pub(super) fn handed(&self, text: &str) -> usize {
        let told = self.model.told.lock().unwrap();
        told.handed.iter().filter(|own| own.contains(text)).count()
    }

    pub(super) fn respawns(&self) -> usize {
        self.r.launched.runs.lock().unwrap().len()
    }

    pub(super) fn overtaken(&self) -> bool {
        self.model.told.lock().unwrap().overtaken
    }

    pub(super) fn remove(&self, id: &str) -> Result<Value, ApiError> {
        self.pulls(Way::Remove, id)
    }

    pub(super) fn pulls(&self, way: Way, id: &str) -> Result<Value, ApiError> {
        pulls(&self.r, self.tool)(way, id)
    }

    fn pulls_later(&self, way: Way, once: &Once) -> Said {
        let (id, tool, store) = (self.first.clone(), self.tool, self.r.ops.store().clone());
        let (pulls, said) = (pulls(&self.r, tool), Said::default());
        let heard = said.clone();
        let then = move || {
            let answer = pulls(way, &id).map_err(|refused| refused.message);
            *heard.lock().unwrap() = Some(answer);
            store.insert(&message(tool, SECOND), T0).unwrap();
        };
        *once.lock().unwrap() = Some(Box::new(then));
        said
    }

    pub(super) fn is_pulled_while_waking(&self, way: Way) -> Said {
        self.pulls_later(way, &self.claude.while_waking)
    }

    pub(super) fn is_pulled_once_typed(&self, way: Way) -> Said {
        self.pulls_later(way, &self.claude.once_typed)
    }

    pub(super) fn all_ran(&self) -> Vec<String> {
        self.model.told.lock().unwrap().ran.clone()
    }

    pub(super) fn rows(&self) -> Vec<Row> {
        let session = session_of(self.tool);
        self.r.ops.store().list(Some(session)).unwrap()
    }

    pub(super) fn keys_and_attaches(&self) -> (usize, usize) {
        let keys = self.r.writes.lock().unwrap().len();
        (keys, self.r.attached.lock().unwrap().len())
    }
}

fn daemon(
    r: &Rig,
    (claude, courier): (&Arc<Claude>, &Arc<ClaudeCourier>),
    host: &Arc<Host>,
    runner: &Arc<Runner>,
) -> Postmen {
    let host: Arc<dyn Hosted> = host.clone();
    let nap: Nap = Arc::new(|_| {});
    let now = r.now();
    let typed = claude.clone();
    let meanwhile: Meanwhile = Arc::new(move || typed.takes_what_was_typed());
    let hosted = HostedVerifier::with_parts(host.clone(), now.clone(), nap);
    let verifier = Arc::new(Routed {
        claude: r.transcript_verifier(meanwhile),
        notchling: Arc::new(hosted),
    });
    let couriers = Couriers {
        claude: courier.clone(),
        codex: runner.clone(),
        antigravity: runner.clone(),
        notchling: Arc::new(NotchlingCourier::new(host)),
    };
    Postmen::build(r.ops.clone(), couriers, verifier, r.acting_switch(), now)
}
