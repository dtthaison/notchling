use crate::acting::Acting;
use crate::acting_ops_tests::{app, code, FakeRoom};
use crate::consent_testkit::verified;
use crate::op_group::OpGroup;
use crate::outbox_courier::Refuse;
use crate::outbox_hosted::{HostedVerifier, Nap, Routed};
use crate::outbox_ops::{OutboxOps, SendArgs};
use crate::outbox_postman::{Couriers, Next, Postman, Postmen, TICK_MS};
use crate::outbox_runners::{link_notchling, Back, Hosted, NotchlingCourier};
use crate::outbox_testkit::Script;
use notchling_engine::outbox::{OutboxStore, Row, State, Via};
use notchling_engine::sessions::Roots;
use notchling_engine::tools::notchling_agent::Delivery as Handoff;
use notchling_engine::tools::notchling_agent::Route;
use notchling_engine::transcript::agent::landed::Landed;
use notchling_local_api::{bind_identity, ops, ApiError, Caller, ClientKind, ErrorCode, Tier};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicI64, Ordering};
use std::sync::{Arc, Mutex};

const T0: i64 = 1_794_697_060_000;
const SESSION: &str = "notchling:5a1b0001";
const BARE: &str = "5a1b0001";
const ME: &str = "s-me";
const OTHER: &str = "s-other";
const STARTED: &str = "It has already started on this message. Press Stop instead.";

#[derive(Default)]
struct FakeHost {
    working: AtomicBool,
    closed: AtomicBool,
    apart: AtomicBool,
    fail: AtomicBool,
    steer_queues: AtomicBool,
    late: AtomicBool,
    in_flight: AtomicBool,
    pipe: Mutex<Vec<String>>,
    asked_back: Mutex<Vec<String>>,
    inside_prompt: Mutex<Option<Box<dyn FnOnce() + Send>>>,
    prompts: Mutex<Vec<(String, String, String, Handoff)>>,
    lines: Mutex<HashMap<String, Landed>>,
    taken_back: Mutex<Vec<String>>,
    inside_take_back: Mutex<Option<Box<dyn FnOnce() + Send>>>,
}

impl FakeHost {
    fn is(&self, outbox: &str) -> Landed {
        self.lines
            .lock()
            .unwrap()
            .get(outbox)
            .copied()
            .unwrap_or(Landed::No)
    }

    fn set(&self, outbox: &str, line: Landed) {
        self.lines.lock().unwrap().insert(outbox.to_string(), line);
    }

    fn calls(&self) -> usize {
        self.prompts.lock().unwrap().len()
    }
}

impl Hosted for FakeHost {
    fn known(&self, id: &str) -> bool {
        id == BARE
    }

    fn working(&self, _id: &str) -> bool {
        self.working.load(Ordering::SeqCst)
    }

    fn open(&self, _id: &str) -> bool {
        !self.closed.load(Ordering::SeqCst)
    }

    fn answers(&self, _id: &str) -> bool {
        self.apart.load(Ordering::SeqCst)
    }

    fn prompt(
        &self,
        id: &str,
        text: &str,
        outbox: &str,
        delivery: Handoff,
    ) -> Result<Route, ApiError> {
        if self.fail.load(Ordering::SeqCst) {
            return Err(ApiError::new(ErrorCode::Failed, "It can't run."));
        }
        let hook = self.inside_prompt.lock().unwrap().take();
        if let Some(hook) = hook {
            hook();
        }
        if self.in_flight.load(Ordering::SeqCst) {
            self.pipe.lock().unwrap().push(outbox.to_string());
            return Err(ApiError::new(
                ErrorCode::Failed,
                "It didn't answer in time.",
            ));
        }
        self.prompts.lock().unwrap().push((
            id.to_string(),
            text.to_string(),
            outbox.to_string(),
            delivery,
        ));
        let (route, line) = match (self.working(id), delivery) {
            (false, _) => (Route::Prompt, Landed::Taken),
            (true, Handoff::Queue) => (Route::Queue, Landed::Queued),
            (true, Handoff::Steer) if self.steer_queues.load(Ordering::SeqCst) => {
                (Route::Steer, Landed::Queued)
            }
            (true, Handoff::Steer) => (Route::Steer, Landed::Taken),
        };
        self.set(outbox, line);
        if self.late.load(Ordering::SeqCst) {
            return Err(ApiError::new(
                ErrorCode::Failed,
                "It didn't answer in time.",
            ));
        }
        Ok(route)
    }

    fn take_back(&self, id: &str, outbox: &str) -> Result<Back, ApiError> {
        let hook = self.inside_take_back.lock().unwrap().take();
        if let Some(hook) = hook {
            hook();
        }
        self.asked_back.lock().unwrap().push(outbox.to_string());
        let piped = std::mem::take(&mut *self.pipe.lock().unwrap());
        for read in piped {
            let line = match self.working(id) {
                true => Landed::Queued,
                false => Landed::Taken,
            };
            self.set(&read, line);
        }
        match self.is(outbox) {
            Landed::Queued => {
                self.set(outbox, Landed::Dropped);
                self.taken_back.lock().unwrap().push(outbox.to_string());
                Ok(Back::Taken)
            }
            Landed::Taken => Ok(Back::Delivered),
            Landed::No | Landed::Dropped | Landed::Lost => Ok(Back::Absent),
        }
    }

    fn landed(&self, _id: &str, outbox: &str) -> Landed {
        self.is(outbox)
    }
}

#[derive(Clone)]
struct Bench {
    outbox: Arc<OutboxOps>,
    host: Arc<FakeHost>,
    clock: Arc<AtomicI64>,
    room: Arc<FakeRoom>,
    acting: Arc<Acting>,
}

fn couriers(host: &Arc<dyn Hosted>) -> Couriers {
    Couriers {
        claude: Arc::new(Refuse),
        codex: Arc::new(Refuse),
        antigravity: Arc::new(Refuse),
        notchling: Arc::new(NotchlingCourier::new(host.clone())),
    }
}

fn postmen(b: &Bench) -> Postmen {
    let host: Arc<dyn Hosted> = b.host.clone();
    let ticks = b.clock.clone();
    let now: crate::outbox_courier::Clock = Arc::new(move || ticks.load(Ordering::SeqCst));
    let nap: Nap = Arc::new(|_| {});
    let verifier = Arc::new(Routed {
        claude: Arc::new(Script::default()),
        notchling: Arc::new(HostedVerifier::with_parts(host.clone(), now.clone(), nap)),
    });
    Postmen::build(
        b.outbox.clone(),
        couriers(&host),
        verifier,
        b.acting.clone(),
        now,
    )
}

fn bench() -> (Bench, Postman) {
    let room = Arc::new(FakeRoom::default());
    room.app.store(true, Ordering::SeqCst);
    let acting = Arc::new(Acting::in_memory(true));
    let roots = Roots {
        main_dir: PathBuf::from("/nonexistent/claude"),
        lanes_file: PathBuf::from("/nonexistent/lanes.json"),
    };
    let outbox = Arc::new(OutboxOps::new(
        Arc::new(OutboxStore::in_memory_for_tests()),
        Arc::new(Mutex::new(json!([]))),
        roots,
        acting.clone(),
        room.clone(),
        None,
    ));
    let host = Arc::new(FakeHost::default());
    let dynamic: Arc<dyn Hosted> = host.clone();
    link_notchling(&outbox, &dynamic);
    let b = Bench {
        outbox,
        host,
        clock: Arc::new(AtomicI64::new(T0)),
        room,
        acting,
    };
    let fresh = postmen(&b).postman(SESSION);
    (b, fresh)
}

impl Bench {
    fn at(&self, ms: i64) -> i64 {
        self.clock.store(ms, Ordering::SeqCst);
        ms
    }

    fn send(&self, text: &str, options: Option<Value>) -> Row {
        self.outbox
            .send(&SendArgs {
                id: SESSION.into(),
                text: text.into(),
                clear_box: false,
                options,
                via: Via::Chat,
            })
            .unwrap()
    }

    fn row(&self, id: &str) -> Option<Row> {
        self.outbox.store().get(id).unwrap()
    }

    fn call(&self, op: &str, args: Value) -> Result<Value, ApiError> {
        self.outbox.call(&app(), op, &args)
    }

    fn agent_call(&self, op: &str, args: Value) -> Result<Value, ApiError> {
        let caller = Caller {
            tier: Tier::Agent,
            client: ClientKind::Cli,
            peer: None,
            pid: Some(4242),
        };
        self.outbox.call(&caller, op, &args)
    }

    fn state(&self, id: &str) -> Option<State> {
        self.row(id).map(|row| row.state)
    }
}

fn steer() -> Option<Value> {
    Some(json!({"delivery": "steer"}))
}

#[test]
fn an_idle_agent_takes_the_message_at_once_and_the_row_is_sent() {
    let (b, mut p) = bench();
    let row = b.send("hello", None);
    p.pass(b.at(T0));
    assert_eq!(b.row(&row.id), None);
    let calls = b.host.prompts.lock().unwrap().clone();
    assert_eq!(
        calls,
        vec![(BARE.into(), "hello".into(), row.id.clone(), Handoff::Queue)]
    );
}

#[test]
fn a_working_agent_queues_the_message_by_default_and_it_stays_in_queue_until_it_lands() {
    let (b, mut p) = bench();
    b.host.working.store(true, Ordering::SeqCst);
    let row = b.send("later", None);
    p.pass(b.at(T0));
    assert_eq!(b.state(&row.id), Some(State::InQueue));
    assert_eq!(b.host.prompts.lock().unwrap()[0].3, Handoff::Queue);
    b.host.set(&row.id, Landed::Taken);
    p.pass(b.at(T0 + TICK_MS));
    assert_eq!(b.row(&row.id), None, "Delivered once the line appears");
}

#[test]
fn steer_hands_the_message_to_the_running_turn() {
    let (b, mut p) = bench();
    b.host.working.store(true, Ordering::SeqCst);
    let row = b.send("now", steer());
    p.pass(b.at(T0));
    assert_eq!(b.host.prompts.lock().unwrap()[0].3, Handoff::Steer);
    assert_eq!(b.row(&row.id), None);
}

#[test]
fn a_restarted_daemon_does_not_send_a_queued_message_again() {
    let (b, mut p) = bench();
    b.host.working.store(true, Ordering::SeqCst);
    let row = b.send("once", None);
    p.pass(b.at(T0));
    assert_eq!(b.state(&row.id), Some(State::InQueue));
    drop(p);
    let mut again = postmen(&b).postman(SESSION);
    again.pass(b.at(T0 + 10 * TICK_MS));
    again.pass(b.at(T0 + 20 * TICK_MS));
    assert_eq!(b.host.calls(), 1);
    assert_eq!(b.state(&row.id), Some(State::InQueue));
}

#[test]
fn a_failed_hand_over_does_not_lose_the_row() {
    let (b, mut p) = bench();
    b.host.fail.store(true, Ordering::SeqCst);
    let row = b.send("try", None);
    assert!(matches!(p.pass(b.at(T0)), Next::At(_) | Next::Done));
    assert!(b.row(&row.id).is_some());
    assert_eq!(b.host.calls(), 0);
}

#[test]
fn a_row_not_yet_handed_over_is_taken_back_like_any_other() {
    let (b, _p) = bench();
    b.host.working.store(true, Ordering::SeqCst);
    let row = b.send("never", None);
    b.call(ops::OUTBOX_REMOVE, json!({"id": row.id})).unwrap();
    assert_eq!(b.row(&row.id), None);
    assert_eq!(b.host.calls(), 0);
}

#[test]
fn a_queued_line_is_taken_back_through_the_runner() {
    let (b, mut p) = bench();
    b.host.working.store(true, Ordering::SeqCst);
    let row = b.send("changed my mind", None);
    p.pass(b.at(T0));
    assert_eq!(b.state(&row.id), Some(State::InQueue));
    b.call(ops::OUTBOX_REMOVE, json!({"id": row.id})).unwrap();
    assert_eq!(b.row(&row.id), None);
    assert_eq!(*b.host.taken_back.lock().unwrap(), vec![row.id.clone()]);
    assert_eq!(b.room.named("outbox.removed").len(), 1);
}

#[test]
fn a_delivered_line_cannot_be_taken_back() {
    let (b, mut p) = bench();
    b.host.working.store(true, Ordering::SeqCst);
    let row = b.send("too late", None);
    p.pass(b.at(T0));
    b.host.set(&row.id, Landed::Taken);
    let e = b
        .call(ops::OUTBOX_REMOVE, json!({"id": row.id}))
        .unwrap_err();
    assert_eq!((e.code, e.message.as_str()), (ErrorCode::Failed, STARTED));
    assert!(b.row(&row.id).is_some());
}

fn said(b: &Bench, by: &str) -> Row {
    b.host.working.store(true, Ordering::SeqCst);
    let row = b.send("by me", Some(json!({"by": by})));
    let mut p = postmen(b).postman(SESSION);
    p.pass(b.at(T0));
    row
}

#[test]
fn unsay_takes_back_the_callers_own_queued_message_only() {
    let (b, _p) = bench();
    let row = said(&b, ME);
    assert_eq!(b.state(&row.id), Some(State::InQueue));
    let _who = bind_identity(Some(verified(OTHER)));
    let e = b
        .agent_call(ops::SESSION_UNSAY, json!({"id": SESSION, "outbox": row.id}))
        .unwrap_err();
    assert_eq!(e.code, ErrorCode::Forbidden);
    assert!(b.row(&row.id).is_some());
    drop(_who);
    let _who = bind_identity(Some(verified(ME)));
    let done = b
        .agent_call(ops::SESSION_UNSAY, json!({"id": SESSION, "outbox": row.id}))
        .unwrap();
    assert_eq!(done, json!({"unsaid": true}));
    assert_eq!(b.row(&row.id), None);
}

#[test]
fn unsay_needs_a_verified_session_and_a_message_of_that_session() {
    let (b, _p) = bench();
    let row = said(&b, ME);
    let e = b
        .agent_call(ops::SESSION_UNSAY, json!({"id": SESSION, "outbox": row.id}))
        .unwrap_err();
    assert_eq!(e.code, ErrorCode::BadRequest);
    let _who = bind_identity(Some(verified(ME)));
    let e = b
        .agent_call(
            ops::SESSION_UNSAY,
            json!({"id": "notchling:other", "outbox": row.id}),
        )
        .unwrap_err();
    assert_eq!(e.code, ErrorCode::BadRequest);
    assert!(
        code(b.agent_call(ops::SESSION_UNSAY, json!({"id": SESSION}))).0 == ErrorCode::BadRequest
    );
}

#[test]
fn unsay_is_refused_for_a_message_the_agent_already_took() {
    let (b, _p) = bench();
    let row = said(&b, ME);
    b.host.set(&row.id, Landed::Taken);
    let _who = bind_identity(Some(verified(ME)));
    let e = b
        .agent_call(ops::SESSION_UNSAY, json!({"id": SESSION, "outbox": row.id}))
        .unwrap_err();
    assert_eq!(e.message, STARTED);
}

#[test]
fn delivery_is_queue_or_steer_and_an_unknown_session_is_refused() {
    let (b, _p) = bench();
    let sent = b
        .call(
            ops::SESSION_SEND,
            json!({"id": SESSION, "text": "x", "delivery": "steer"}),
        )
        .unwrap();
    let row = b.row(sent["outboxId"].as_str().unwrap()).unwrap();
    assert_eq!(row.options.unwrap()["delivery"], "steer");
    let e = b
        .call(
            ops::SESSION_SEND,
            json!({"id": SESSION, "text": "x", "delivery": "now"}),
        )
        .unwrap_err();
    assert_eq!(e.code, ErrorCode::BadRequest);
    let e = b
        .call(
            ops::SESSION_SEND,
            json!({"id": "notchling:nope", "text": "x"}),
        )
        .unwrap_err();
    assert_eq!(e.code, ErrorCode::BadRequest);
}

#[path = "claim_tests.rs"]
mod claim_tests;
#[cfg(test)]
#[path = "hosted_more_tests.rs"]
mod more;

#[path = "granted_tests.rs"]
mod granted_tests;

#[path = "stuck_tests.rs"]
mod stuck_tests;
