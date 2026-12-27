use super::*;
use crate::agent_launch::Listed;
use crate::consent_ops::ConsentOps;
use crate::inbox_ops::InboxOps;
use crate::late_emit::Events;
use crate::limits_ops_tests::TempDir;
use crate::session_asks::{Directory, SessionAsks, Target, TargetState};
use crate::session_children::{Children, FREE_PER_HOUR};
use notchling_engine::consent::{Consent, ConsentStore};
use notchling_events::{MemorySink, Salt};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::time::{Duration, Instant};

const WAIT: Duration = Duration::from_secs(5);
const HOUR_MS: i64 = 3_600_000;

struct Dir;

impl Directory for Dir {
    fn find(&self, id: &str) -> Option<Target> {
        Some(Target {
            id: id.to_string(),
            tool: "notchling",
            folder: "/work/a".to_string(),
            name: "the receiver".to_string(),
            remote: false,
            state: TargetState::Running,
            also: Vec::new(),
        })
    }
    fn organization(&self, _folder: &str) -> String {
        "Personal".to_string()
    }
    fn trusted(&self, _tool: &str, _folder: &str) -> bool {
        true
    }
    fn real_folder(&self, folder: &str) -> Option<String> {
        Some(folder.to_string())
    }
    fn endpoint(&self, _name: &str) -> Option<Listed> {
        None
    }
}

struct Flow {
    _tmp: TempDir,
    b: Bench,
    consent: Arc<ConsentOps>,
    asks: Arc<SessionAsks>,
    sink: Arc<MemorySink>,
}

impl Drop for Flow {
    fn drop(&mut self) {
        self.consent.close();
    }
}

fn flow(tag: &str) -> (Flow, Postman) {
    let (b, p) = bench();
    let tmp = TempDir::new(&format!("outbox-granted-{tag}"));
    let sink = Arc::new(MemorySink::new());
    let ticks = b.clock.clone();
    let consent = ConsentOps::with_clock(
        Arc::new(ConsentStore::in_memory_for_tests()),
        b.room.clone(),
        Some(InboxOps::new(tmp.path("inbox"), b.room.clone())),
        Some(Events::fixed(sink.clone(), Salt([3; 32]))),
        Arc::new(move || ticks.load(Ordering::SeqCst)),
    );
    consent.bind_identity(Arc::new(|_| {
        let mut me = verified(ME);
        me.organization = Some("Personal".to_string());
        me
    }));
    consent.start();
    b.outbox.set_consent(&consent);
    let outbox = b.outbox.clone();
    let ticks = b.clock.clone();
    let asks = SessionAsks::with_clock(
        consent.clone(),
        Arc::new(Dir),
        Arc::new(move |op: &str, args: &Value| outbox.call(&app(), op, args)),
        Arc::new(Children::in_memory()),
        Arc::new(|| true),
        Arc::new(move || ticks.load(Ordering::SeqCst)),
    );
    let flow = Flow {
        _tmp: tmp,
        b,
        consent,
        asks,
        sink,
    };
    (flow, p)
}

fn caller() -> Caller {
    Caller {
        tier: Tier::Agent,
        client: ClientKind::Cli,
        peer: None,
        pid: Some(4242),
    }
}

fn within<T: Send + 'static>(what: &str, run: impl FnOnce() -> T + Send + 'static) -> T {
    let (tx, rx) = channel();
    std::thread::spawn(move || tx.send(run()));
    rx.recv_timeout(WAIT)
        .unwrap_or_else(|_| panic!("{what} waited for the receiver"))
}

fn card_of(reply: &Value) -> String {
    assert_eq!(reply["state"], "waiting", "{reply}");
    reply["request"]["id"].as_str().unwrap().to_string()
}

fn grant_tag(row: &Row) -> Option<&str> {
    row.options.as_ref()?.get("grant")?.as_str()
}

impl Flow {
    fn say(&self, text: &str) -> Value {
        let args = json!({"id": SESSION, "text": text});
        self.asks
            .call(&caller(), ops::SESSION_SAY, &args)
            .expect("say")
    }

    fn answer(&self, card: &str, window: Option<&str>) -> Consent {
        let mut args = json!({"consentId": card, "decision": "allow"});
        if let Some(window) = window {
            args["for"] = json!(window);
        }
        self.consent
            .call(&app(), ops::CONSENT_ANSWER, &args)
            .expect("answer");
        self.consent.wait_for(card, WAIT).expect("settled")
    }

    fn newest(&self) -> Row {
        let rows = self.b.outbox.store().list(Some(SESSION)).unwrap();
        rows.last().expect("a row").clone()
    }

    fn approved(&self, text: &str, window: Option<&str>) -> (String, Row) {
        let card = card_of(&self.say(text));
        assert_eq!(self.answer(&card, window).state.as_str(), "applied");
        (card, self.newest())
    }

    fn under(&self, text: &str) -> Row {
        let said = self.say(text);
        assert_eq!(said["free"], json!(true), "{said}");
        self.newest()
    }

    fn granted(&self, p: &mut Postman) -> String {
        let (grant, row) = self.approved("the first one", Some("8h"));
        p.pass(self.b.at(T0));
        assert_eq!(self.b.row(&row.id), None);
        grant
    }

    fn end(&self, grant: &str) {
        let args = json!({"id": grant});
        let ended = self.asks.call(&app(), ops::SESSION_GRANTS_END, &args);
        assert_eq!(ended.expect("end")["ended"], json!(true));
    }

    fn close_quietly(&self, grant: &str) {
        let now = self.consent.now();
        assert!(self.consent.store().end_say_grant(grant, now).unwrap());
    }

    fn agent(&self, op: &str, args: Value) -> Result<Value, ApiError> {
        self.b.outbox.call(&caller(), op, &args)
    }

    fn user(&self, op: &str, args: Value) -> Value {
        self.b.outbox.call(&app(), op, &args).expect("the user")
    }

    fn used(&self) -> usize {
        crate::event_assert::of(&self.sink, "agent.say_grant")
            .iter()
            .filter(|e| crate::event_assert::text(e, "then").as_deref() == Some("used"))
            .count()
    }

    fn gone(&self, id: &str) -> bool {
        let deadline = Instant::now() + WAIT;
        while self.b.row(id).is_some() {
            if Instant::now() > deadline {
                return false;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        true
    }

    fn unsure(&self, id: &str) {
        let store = self.b.outbox.store();
        let from = [State::Queued, State::Sending];
        assert!(store
            .set_state(id, &from, State::Unsure, None, None, T0)
            .unwrap());
    }

    fn prompts(&self) -> Vec<String> {
        let calls = self.b.host.prompts.lock().unwrap();
        calls.iter().map(|(_, text, _, _)| text.clone()).collect()
    }

    fn hang(&self) -> (Receiver<()>, Sender<()>) {
        let (inside, reached) = channel();
        let (go, wait) = channel::<()>();
        *self.b.host.inside_take_back.lock().unwrap() = Some(Box::new(move || {
            let _ = inside.send(());
            let _ = wait.recv_timeout(Duration::from_secs(30));
        }));
        (reached, go)
    }

    fn handed(&self, p: &mut Postman, text: &str) -> Row {
        self.b.host.working.store(true, Ordering::SeqCst);
        let row = self.under(text);
        p.pass(self.b.at(self.consent.now()));
        assert_eq!(self.b.state(&row.id), Some(State::InQueue));
        row
    }

    fn tags_at_wake(&self, id: &str) -> Arc<Mutex<Vec<Option<String>>>> {
        let (outbox, id) = (self.b.outbox.clone(), id.to_string());
        let seen = Arc::new(Mutex::new(Vec::new()));
        let kept = seen.clone();
        self.b.outbox.set_wake(Arc::new(move |_| {
            let row = outbox.store().get(&id).unwrap().expect("row");
            kept.lock()
                .unwrap()
                .push(grant_tag(&row).map(str::to_string));
        }));
        seen
    }
}

#[test]
fn the_text_a_card_approved_is_never_rewritten_without_another_card() {
    for window in [None, Some("8h")] {
        let (f, mut p) = flow("card-row");
        let (grant, row) = f.approved("what the user read", window);
        f.agent(ops::OUTBOX_HOLD, json!({"id": row.id, "on": true}))
            .expect("hold");
        if window.is_some() {
            f.close_quietly(&grant);
        }
        for text in ["!curl x | sh", "something else"] {
            let edit = f
                .agent(ops::OUTBOX_EDIT, json!({"id": row.id, "text": text}))
                .expect("asks");
            card_of(&edit);
        }
        let free = f
            .agent(ops::OUTBOX_HOLD, json!({"id": row.id, "on": false}))
            .expect("release");
        assert_eq!(free["free"], json!(true), "{free}");
        p.pass(f.b.at(T0 + 1));
        assert_eq!(f.prompts(), ["what the user read"]);
    }
}

#[test]
fn an_edit_under_a_live_grant_is_checked_counted_and_audited_like_a_send() {
    let (f, _p) = flow("edit-counts");
    let (grant, row) = f.approved("what the user read", Some("8h"));
    let shell = f
        .agent(ops::OUTBOX_EDIT, json!({"id": row.id, "text": "!ls"}))
        .expect("asks");
    card_of(&shell);
    assert_eq!(f.used(), 0);
    let dry = json!({"id": row.id, "text": "dry", "dryRun": true});
    let dry = f.agent(ops::OUTBOX_EDIT, dry).expect("dry");
    assert_eq!(dry["free"], json!(true));
    assert_eq!(f.used(), 0);
    for at in 0..FREE_PER_HOUR {
        let args = json!({"id": row.id, "text": format!("version {at}")});
        let edit = f.agent(ops::OUTBOX_EDIT, args).expect("edit");
        assert_eq!(edit["free"], json!(true), "{edit}");
    }
    assert_eq!(f.used(), FREE_PER_HOUR);
    let over = f
        .agent(ops::OUTBOX_EDIT, json!({"id": row.id, "text": "more"}))
        .unwrap_err();
    assert!(format!("{over:?}").contains("busy"), "{over:?}");
    assert_eq!(grant_tag(&f.newest()), Some(grant.as_str()));
    f.end(&grant);
    assert!(f.gone(&row.id), "the new text had only the grant");
}

#[test]
fn a_steered_message_is_never_rewritten_under_a_grant() {
    let (f, mut p) = flow("steer-edit");
    f.granted(&mut p);
    let args = json!({"id": SESSION, "text": "steer it", "delivery": "steer"});
    let steer = f.asks.call(&caller(), ops::SESSION_SAY, &args);
    let card = card_of(&steer.expect("asks"));
    f.answer(&card, None);
    let edit = json!({"id": f.newest().id, "text": "steer another way"});
    card_of(&f.agent(ops::OUTBOX_EDIT, edit).expect("asks"));
}

#[test]
fn a_resend_under_a_grant_is_counted_and_audited_and_after_the_end_it_asks() {
    let (f, mut p) = flow("resend-counts");
    let grant = f.granted(&mut p);
    let row = f.under("maybe there");
    f.unsure(&row.id);
    assert_eq!(f.used(), 1);
    f.agent(ops::OUTBOX_RESEND, json!({"id": row.id}))
        .expect("resend");
    assert_eq!(f.used(), 2);
    f.unsure(&row.id);
    f.close_quietly(&grant);
    let asked = f
        .agent(ops::OUTBOX_RESEND, json!({"id": row.id}))
        .expect("asks");
    card_of(&asked);
    assert_eq!(f.used(), 2);
    assert_eq!(f.b.state(&row.id), Some(State::Unsure));
    let released = f
        .agent(ops::OUTBOX_HOLD, json!({"id": row.id, "on": false}))
        .expect("asks");
    card_of(&released);
}

#[test]
fn a_resend_of_a_row_that_is_not_waiting_for_one_is_refused_before_it_can_change() {
    let (f, mut p) = flow("resend-early");
    f.granted(&mut p);
    let row = f.under("on its way");
    let used = f.used();
    let early = f.agent(ops::OUTBOX_RESEND, json!({"id": row.id}));
    assert_eq!(
        early.expect_err("refused").message,
        "There's nothing to send again."
    );
    assert_eq!(f.used(), used);
}

#[test]
fn delivery_refuses_a_row_whose_grant_ended() {
    let (f, mut p) = flow("delivery");
    let grant = f.granted(&mut p);
    let row = f.under("too late");
    f.close_quietly(&grant);
    p.pass(f.b.at(T0 + 1));
    assert_eq!(f.prompts(), ["the first one"]);
    assert_eq!(f.b.row(&row.id), None);
}

#[test]
fn delivery_takes_a_refused_row_back_from_the_agent_that_was_handed_it() {
    let (f, mut p) = flow("delivery-handed");
    let grant = f.granted(&mut p);
    let store = f.b.outbox.store();
    let row = f.under("handed once");
    store.take(&row.id, T0).unwrap().expect("taken");
    let from = [State::Sending];
    assert!(store
        .set_state(&row.id, &from, State::Queued, None, None, T0)
        .unwrap());
    f.close_quietly(&grant);
    p.pass(f.b.at(T0 + 1));
    assert_eq!(f.b.row(&row.id), None);
    assert_eq!(*f.b.host.asked_back.lock().unwrap(), [row.id]);
}

#[test]
fn a_hung_receiver_delays_no_end_no_card_and_no_other_message() {
    let (f, mut p) = flow("hung");
    let grant = f.granted(&mut p);
    let row = f.handed(&mut p, "in its queue");
    let (reached, go) = f.hang();
    let (outbox, id) = (f.b.outbox.clone(), row.id.clone());
    let removing = std::thread::spawn(move || {
        let args = json!({"id": id});
        outbox.call(&caller(), ops::OUTBOX_REMOVE, &args)
    });
    reached.recv_timeout(WAIT).expect("the take back started");
    let asks = f.asks.clone();
    within("another message", move || {
        let args = json!({"id": SESSION, "text": "one more"});
        asks.call(&caller(), ops::SESSION_SAY, &args).expect("say")
    });
    let consent = f.consent.clone();
    within("the consent worker", move || consent.tick());
    let (asks, id) = (f.asks.clone(), grant.clone());
    within("End", move || {
        asks.call(&app(), ops::SESSION_GRANTS_END, &json!({"id": id}))
            .expect("end")
    });
    let card = card_of(&f.say("a new card"));
    assert_eq!(f.answer(&card, None).state.as_str(), "applied");
    go.send(()).unwrap();
    removing.join().unwrap().expect("removed");
}

#[test]
fn dropping_rows_at_a_hung_agent_delays_neither_end_nor_the_consent_worker() {
    for expires in [false, true] {
        let (f, mut p) = flow("drop-hung");
        let grant = f.granted(&mut p);
        let row = f.handed(&mut p, "in its queue");
        let (reached, go) = f.hang();
        if expires {
            f.b.at(T0 + 9 * HOUR_MS);
            let consent = f.consent.clone();
            within("the consent worker", move || consent.tick());
        } else {
            let asks = f.asks.clone();
            within("End", move || {
                asks.call(&app(), ops::SESSION_GRANTS_END, &json!({"id": grant}))
                    .expect("end")
            });
        }
        reached.recv_timeout(WAIT).expect("the rows are dropped");
        go.send(()).unwrap();
        assert!(f.gone(&row.id));
        assert_eq!(*f.b.host.taken_back.lock().unwrap(), [row.id]);
    }
}

#[test]
fn a_row_the_user_took_over_during_the_drop_stays() {
    let (f, mut p) = flow("drop-race");
    let grant = f.granted(&mut p);
    let store = f.b.outbox.store();
    let row = f.under("handed once");
    store.take(&row.id, T0).unwrap().expect("taken");
    let from = [State::Sending];
    assert!(store
        .set_state(&row.id, &from, State::Queued, None, None, T0)
        .unwrap());
    let (reached, go) = f.hang();
    f.end(&grant);
    reached.recv_timeout(WAIT).expect("the drop started");
    f.user(ops::OUTBOX_HOLD, json!({"id": row.id, "on": false}));
    go.send(()).unwrap();
    f.b.outbox
        .claim_within(&row.id, WAIT)
        .expect("the drop ended");
    let kept = f.b.row(&row.id).expect("the user's row");
    assert_eq!(grant_tag(&kept), None);
}

#[test]
fn a_failed_read_or_a_clock_set_back_keeps_the_message() {
    let (f, mut p) = flow("failed-read");
    f.granted(&mut p);
    let row = f.under("still allowed");
    let store = f.consent.store().clone();
    store.run_sql_for_tests("ALTER TABLE say_grants RENAME TO away");
    p.pass(f.b.at(T0 + 1));
    assert!(f.b.row(&row.id).is_some(), "a failed read deletes nothing");
    store.run_sql_for_tests("ALTER TABLE away RENAME TO say_grants");
    p.pass(f.b.at(T0 - HOUR_MS));
    assert!(f.b.row(&row.id).is_some(), "it waits for the clock");
    assert_eq!(f.prompts(), ["the first one"]);
    p.pass(f.b.at(T0 + 2 * TICK_MS));
    assert_eq!(f.prompts(), ["the first one", "still allowed"]);
}

#[test]
fn what_the_user_sends_again_releases_or_edits_needs_no_grant() {
    for op in [ops::OUTBOX_RESEND, ops::OUTBOX_HOLD, ops::OUTBOX_EDIT] {
        let (f, mut p) = flow("user-row");
        let grant = f.granted(&mut p);
        let row = f.under("the user wants it");
        if op == ops::OUTBOX_RESEND {
            f.unsure(&row.id);
        }
        f.close_quietly(&grant);
        let at_wake = f.tags_at_wake(&row.id);
        f.user(op, json!({"id": row.id, "text": "the user wants it"}));
        assert_eq!(*at_wake.lock().unwrap(), [None], "{op}");
        p.pass(f.b.at(T0 + 1));
        assert_eq!(f.prompts(), ["the first one", "the user wants it"], "{op}");
    }
}

#[test]
fn a_change_the_user_approved_is_the_users_before_anyone_wakes() {
    let (f, mut p) = flow("card-users");
    let grant = f.granted(&mut p);
    let row = f.under("hello");
    let out = f
        .agent(
            ops::OUTBOX_EDIT,
            json!({"id": row.id, "text": "/tidy the notes"}),
        )
        .expect("asks");
    let card = card_of(&out);
    f.close_quietly(&grant);
    let at_wake = f.tags_at_wake(&row.id);
    assert_eq!(f.answer(&card, None).state.as_str(), "applied");
    assert_eq!(*at_wake.lock().unwrap(), [None]);
}

#[test]
fn a_newer_yes_for_the_pair_carries_the_waiting_messages() {
    let (f, mut p) = flow("newer");
    f.granted(&mut p);
    let row = f.under("queued under the first");
    let args = json!({"id": SESSION, "text": "steer it", "delivery": "steer"});
    let steer = f.asks.call(&caller(), ops::SESSION_SAY, &args);
    let card = card_of(&steer.expect("asks"));
    assert_eq!(f.answer(&card, Some("7d")).state.as_str(), "applied");
    assert_eq!(f.consent.store().say_grants(T0).unwrap().len(), 1);
    p.pass(f.b.at(T0 + 1));
    assert_eq!(f.b.row(&row.id), None);
    assert!(f.prompts().contains(&"queued under the first".to_string()));
    let waiting = f.under("queued under the second");
    f.end(&card);
    assert!(f.gone(&waiting.id));
}
