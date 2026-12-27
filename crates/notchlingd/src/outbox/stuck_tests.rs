use super::*;
use crate::outbox_courier::Courier;
use crate::outbox_runners::runner_facts;
use crate::outbox_testkit::{rig, Rig, IDLE};
use notchling_engine::outbox::{
    Facts, New, Tool, Tried, TryEnd, Why, GONE_AFTER_MS, UNSURE_HOLD_MS, VERIFY_LOOK_MS,
};
use notchling_engine::transcript::sent::Seen;
use std::sync::atomic::AtomicUsize;

const FIRST: &str = "the first message";
const SECOND: &str = "the second message";
const KNOWN_WAIT_MS: i64 = GONE_AFTER_MS + VERIFY_LOOK_MS + UNSURE_HOLD_MS + 2 * VERIFY_LOOK_MS;
const DIES: i64 = T0 + 60_000;
const NEW_PROCESS: i64 = T0 + 65_000;
const NEXT_DAY: i64 = T0 + 8 * 3_600_000;
const STEP_MS: i64 = 2_000;
const THREADS: usize = 8;

#[derive(Debug, Clone, Copy, PartialEq)]
enum Died {
    Session,
    Notchling,
    Both,
    Mac,
}

const DEATHS: [Died; 4] = [Died::Session, Died::Notchling, Died::Both, Died::Mac];

#[derive(Debug, Clone, Copy)]
struct Cell {
    tool: Tool,
    state: State,
    why: Option<Why>,
    died: Died,
    back: bool,
}

fn states_of(why: Why) -> &'static [State] {
    match why {
        Why::Dialog | Why::Queue | Why::Turn | Why::Retry => &[State::Waiting],
        Why::Checking | Why::Unreadable | Why::LoginNeeded => &[State::Waiting],
        Why::Wake | Why::Untrusted => &[State::Waiting],
        Why::Answer => &[State::Waiting, State::Unsure],
        Why::NotFound => &[State::Gone, State::Unsure],
        Why::Restart | Why::Dropped | Why::TakenBack | Why::Lost => &[State::Unsure],
        Why::NotCleared | Why::Mixed => &[State::Box],
    }
}

fn cells(tool: Tool) -> Vec<Cell> {
    let mut all = Vec::new();
    for &state in State::ALL {
        let kept = Why::ALL
            .iter()
            .copied()
            .filter(|why| why.stored().is_some());
        let known = kept.filter(|why| states_of(*why).contains(&state));
        for why in std::iter::once(None).chain(known.map(Some)) {
            for died in DEATHS {
                for back in [false, true] {
                    all.push(Cell {
                        tool,
                        state,
                        why,
                        died,
                        back,
                    });
                }
            }
        }
    }
    all
}

#[derive(Default)]
struct Runner {
    dead: AtomicBool,
    took: Mutex<Vec<String>>,
}

impl Courier for Runner {
    fn facts(&self, _row: &Row, now_ms: i64) -> Facts {
        runner_facts(now_ms, false)
    }

    fn deliver(&self, row: &Row, _guarded: bool) -> (TryEnd, Tried, Option<String>) {
        let ran = !self.dead.load(Ordering::SeqCst);
        let tried = Tried {
            pasted: ran,
            entered: ran,
        };
        if !ran {
            return (TryEnd::AttachFailed, tried, None);
        }
        self.took.lock().unwrap().push(row.text.clone());
        (TryEnd::Ok, tried, None)
    }

    fn close(&self, _session: &str) {}

    fn verifies(&self) -> bool {
        false
    }
}

fn session_of(tool: Tool) -> &'static str {
    match tool {
        Tool::Claude => IDLE,
        Tool::Codex => "codex:0c0de001",
        Tool::Antigravity => "agy:0a9e0001",
        Tool::Notchling => SESSION,
    }
}

fn holds_the_next(state: State) -> bool {
    match state {
        State::Queued | State::Waiting | State::Sending | State::InQueue => true,
        State::Box | State::Stopped | State::Gone => true,
        State::Unsure => false,
    }
}

fn rests(row: &Row) -> bool {
    match row.state {
        State::Queued | State::Sending | State::InQueue => false,
        State::Waiting => row.why == Some(Why::Retry) && row.next_ms.is_some(),
        State::Unsure | State::Box | State::Stopped | State::Gone => true,
    }
}

fn stuck(first: &Option<Row>, second: &Option<Row>) -> Option<&'static str> {
    if first.as_ref().is_some_and(|row| !rests(row)) {
        return Some("first");
    }
    let held = first.as_ref().is_some_and(|row| holds_the_next(row.state));
    let waits = second.as_ref().is_some_and(|row| !rests(row));
    (waits && !held).then_some("second")
}

fn may_send(state: State) -> usize {
    match state {
        State::Queued | State::Waiting | State::Gone => 1,
        State::Sending | State::InQueue | State::Unsure | State::Box | State::Stopped => 0,
    }
}

fn queue_ends_as(tool: Tool, died: Died) -> Why {
    match (tool, died) {
        (Tool::Claude, Died::Notchling) => Why::Dropped,
        (Tool::Claude | Tool::Notchling, _) => Why::Lost,
        (Tool::Codex | Tool::Antigravity, _) => Why::Dropped,
    }
}

struct World {
    r: Rig,
    host: Arc<FakeHost>,
    runner: Arc<Runner>,
    process: (u32, Option<i64>),
}

impl World {
    fn new() -> World {
        let r = rig();
        let host = Arc::new(FakeHost::default());
        let dynamic: Arc<dyn Hosted> = host.clone();
        link_notchling(&r.ops, &dynamic);
        let process = r.files.processes.lock().unwrap()[IDLE];
        World {
            r,
            host,
            runner: Arc::default(),
            process,
        }
    }

    fn reset(&self, transcript: &str) {
        let store = self.r.ops.store();
        for row in store.list(None).unwrap() {
            assert!(store.delete(&row.id).unwrap());
        }
        self.r.clock.store(T0, Ordering::SeqCst);
        self.r.writes.lock().unwrap().clear();
        self.host.closed.store(false, Ordering::SeqCst);
        self.host.lines.lock().unwrap().clear();
        self.host.prompts.lock().unwrap().clear();
        self.runner.dead.store(false, Ordering::SeqCst);
        self.runner.took.lock().unwrap().clear();
        let (files, job) = (&self.r.files, || IDLE.to_string());
        let path = Some(transcript.to_string());
        let mut rows = files.rows.lock().unwrap();
        rows.get_mut(IDLE).unwrap().transcript_path = path;
        files.states.lock().unwrap().remove(IDLE);
        files.processes.lock().unwrap().insert(job(), self.process);
        files.statuses.lock().unwrap().insert(job(), "idle".into());
    }

    fn daemon(&self) -> Postmen {
        let host: Arc<dyn Hosted> = self.host.clone();
        let nap: Nap = Arc::new(|_| {});
        let now = self.r.now();
        let hosted = HostedVerifier::with_parts(host.clone(), now.clone(), nap);
        let verifier = Arc::new(Routed {
            claude: self.r.transcript_verifier(),
            notchling: Arc::new(hosted),
        });
        let couriers = Couriers {
            claude: self.r.new_courier(),
            codex: self.runner.clone(),
            antigravity: self.runner.clone(),
            notchling: Arc::new(NotchlingCourier::new(host)),
        };
        let acting = self.r.acting_switch();
        Postmen::build(self.r.ops.clone(), couriers, verifier, acting, now)
    }

    fn at(&self, ms: i64) -> i64 {
        self.r.clock.fetch_max(ms, Ordering::SeqCst).max(ms)
    }

    fn row(&self, id: &str) -> Option<Row> {
        self.r.ops.store().get(id).unwrap()
    }

    fn insert(&self, tool: Tool, text: &str) -> String {
        let new = New {
            session: session_of(tool).into(),
            tool,
            text: text.into(),
            options: None,
            via: Via::Chat,
            clear_box: false,
        };
        self.r.ops.store().insert(&new, T0).unwrap().id
    }

    fn put(&self, id: &str, cell: Cell) {
        let store = self.r.ops.store();
        let take = || {
            store.take(id, T0).unwrap().unwrap();
            store.set_seen(id, Seen::default()).unwrap();
        };
        let from = match cell.state {
            State::Queued => return,
            State::Sending => return take(),
            State::Waiting => State::Queued,
            State::InQueue | State::Unsure | State::Box | State::Stopped | State::Gone => {
                take();
                State::Sending
            }
        };
        let moved = match cell.why {
            Some(Why::TakenBack) => store.take_back(id, T0),
            why => store.set_state(id, &[from], cell.state, why, None, T0),
        };
        assert!(moved.unwrap());
        if cell.state == State::InQueue {
            self.host.set(id, Landed::Queued);
        }
    }

    fn kill(&self, first: &str, cell: Cell) {
        let session = cell.died != Died::Notchling;
        match cell.tool {
            Tool::Claude if session => self.kill_claude(cell),
            Tool::Claude => {}
            Tool::Codex | Tool::Antigravity => {
                let dead = session && !cell.back;
                self.runner.dead.store(dead, Ordering::SeqCst);
            }
            Tool::Notchling => {
                self.host.closed.store(!cell.back, Ordering::SeqCst);
                if cell.back && self.host.is(first) == Landed::Queued {
                    self.host.set(first, Landed::Lost);
                }
            }
        }
    }

    fn kill_claude(&self, cell: Cell) {
        let files = &self.r.files;
        let job = || IDLE.to_string();
        let state = match (cell.back, cell.died) {
            (true, _) | (_, Died::Mac) => "working",
            _ => "failed",
        };
        files.states.lock().unwrap().insert(job(), state.into());
        files.processes.lock().unwrap().remove(IDLE);
        files.statuses.lock().unwrap().remove(IDLE);
        if cell.back {
            let process = (200, Some(NEW_PROCESS));
            files.processes.lock().unwrap().insert(job(), process);
            files.statuses.lock().unwrap().insert(job(), "idle".into());
        }
    }

    fn sent(&self, text: &str) -> usize {
        let typed = self.r.writes.lock().unwrap().concat();
        let prompts = self.host.prompts.lock().unwrap();
        let took = self.runner.took.lock().unwrap();
        let hosted = prompts.iter().filter(|call| call.1.contains(text));
        let ran = took.iter().filter(|sent| sent.contains(text));
        typed.matches(text).count() + hosted.count() + ran.count()
    }

    fn remove(&self, row: &Row) -> Result<Value, ApiError> {
        let args = json!({"id": row.id});
        self.r.ops.call(&app(), ops::OUTBOX_REMOVE, &args)
    }
}

fn wrong_in(w: &World, cell: Cell, transcripts: &Transcripts) -> Option<String> {
    w.reset(match cell.state {
        State::InQueue => &transcripts.queued,
        _ => &transcripts.plain,
    });
    let first = w.insert(cell.tool, FIRST);
    w.put(&first, cell);
    let second = w.insert(cell.tool, SECOND);
    let mut postman = w.daemon().postman(session_of(cell.tool));
    if cell.state == State::InQueue {
        for at in (T0 + STEP_MS..DIES).step_by(STEP_MS as usize) {
            postman.pass(w.at(at));
        }
    }
    w.at(DIES);
    w.kill(&first, cell);
    let mut now = match (cell.died, cell.back) {
        (Died::Session, _) => w.at(DIES),
        (_, true) => w.at(NEW_PROCESS + STEP_MS),
        (_, false) => w.at(NEXT_DAY),
    };
    if cell.died != Died::Session {
        w.r.ops.load(now);
        postman = w.daemon().postman(session_of(cell.tool));
    }
    let (end, mut settled_at) = (now + KNOWN_WAIT_MS, None);
    let mut asleep = false;
    while now <= end && !asleep {
        let next = postman.pass(now);
        let settled = stuck(&w.row(&first), &w.row(&second)).is_none();
        let since = *settled_at.get_or_insert(now);
        if !settled {
            settled_at = None;
        } else if now - since >= VERIFY_LOOK_MS {
            break;
        }
        asleep = next == Next::Done;
        now = w.at(match next {
            Next::At(at) => at.max(now + STEP_MS),
            Next::Done => now,
        });
    }
    let (one, two) = (w.row(&first), w.row(&second));
    let shown = |row: &Option<Row>| match row {
        Some(row) => format!("{:?} {:?}", row.state, row.why),
        None => "sent".into(),
    };
    let both = format!("{} | {} (asleep: {asleep})", shown(&one), shown(&two));
    if let Some(which) = stuck(&one, &two) {
        return Some(format!("the {which} is stuck: {both}"));
    }
    if w.sent(FIRST) > may_send(cell.state) {
        return Some(format!("sent again: {both}"));
    }
    let ends = Some(queue_ends_as(cell.tool, cell.died));
    if cell.state == State::InQueue && one.as_ref().and_then(|row| row.why) != ends {
        return Some(format!("not {ends:?}: {both}"));
    }
    let left = [&one, &two].into_iter().flatten();
    let refused = left.map(|row| w.remove(row)).find_map(Result::err);
    refused.map(|e| format!("no button: {both}: {}", e.message))
}

struct Transcripts {
    dir: PathBuf,
    queued: String,
    plain: String,
}

fn transcripts() -> Transcripts {
    let folder = format!("notchling-stuck-{}", std::process::id());
    let dir = std::env::temp_dir().join(folder);
    std::fs::create_dir_all(&dir).unwrap();
    let before = json!({
        "type": "queue-operation", "operation": "dequeue",
        "timestamp": "2026-11-14T22:56:40.000Z", "sessionId": "idle",
    });
    let queued = json!({
        "type": "queue-operation", "operation": "enqueue", "content": FIRST,
        "timestamp": "2026-11-14T22:57:41.000Z", "sessionId": "idle",
    });
    let write = |name: &str, lines: String| {
        let path = dir.join(name);
        std::fs::write(&path, lines).unwrap();
        path.to_string_lossy().into_owned()
    };
    Transcripts {
        queued: write("queued.jsonl", format!("{before}\n{queued}\n")),
        plain: write("plain.jsonl", format!("{before}\n")),
        dir,
    }
}

#[test]
fn no_message_is_stuck_whatever_died_and_whether_it_came_back() {
    let transcripts = transcripts();
    let cells: Vec<Cell> = Tool::ALL.iter().flat_map(|tool| cells(*tool)).collect();
    let (next, wrong) = (AtomicUsize::new(0), Mutex::new(Vec::new()));
    std::thread::scope(|scope| {
        for _ in 0..THREADS {
            scope.spawn(|| {
                let w = World::new();
                while let Some(&cell) = cells.get(next.fetch_add(1, Ordering::SeqCst)) {
                    if let Some(why) = wrong_in(&w, cell, &transcripts) {
                        wrong.lock().unwrap().push(format!("{cell:?}: {why}"));
                    }
                }
            });
        }
    });
    let wrong = wrong.into_inner().unwrap();
    std::fs::remove_dir_all(&transcripts.dir).unwrap();
    assert!(wrong.is_empty(), "{}\n{}", wrong.len(), wrong.join("\n"));
}
