use super::*;
use crate::acting::Acting;
use crate::acting_ops_tests::{app, row, sessions, FakeRoom};
use crate::consent_ops::ConsentOps;
use crate::consent_testkit::{agent_caller, shell, verified};
use crate::inbox_ops::InboxOps;
use crate::late_emit::Events;
use crate::limits_ops_tests::TempDir;
use notchling_engine::consent::{Consent, ConsentStore};
use notchling_engine::outbox::OutboxStore;
use notchling_engine::sessions::Roots;
use notchling_events::{MemorySink, Salt};
use notchling_local_api::bind_identity;
use std::path::PathBuf;
use std::sync::atomic::Ordering;
use std::time::Duration;

const OWN: &str = "5b6c7d8e-1f2a-4b3c-8d4e-9f0a1b2c3d4e";
const OTHER: &str = "job-idle";
const SECRET: &str = "planted message of another session";

struct Rig {
    _tmp: TempDir,
    ops: Arc<OutboxOps>,
    consent: Arc<ConsentOps>,
}

impl Drop for Rig {
    fn drop(&mut self) {
        self.consent.close();
    }
}

fn rig(tag: &str) -> Rig {
    let tmp = TempDir::new(&format!("outbox-asks-{tag}"));
    let mut all = sessions();
    all.as_array_mut().unwrap().push(row(
        OWN,
        json!({"job": "uuid0001"}),
        "completed",
        Some(&format!("/tmp/none/{OWN}.jsonl")),
    ));
    let room = Arc::new(FakeRoom::default());
    room.app.store(true, Ordering::SeqCst);
    let roots = Roots {
        main_dir: PathBuf::from("/nonexistent/claude"),
        lanes_file: PathBuf::from("/nonexistent/lanes.json"),
    };
    let ops = Arc::new(OutboxOps::new(
        Arc::new(OutboxStore::in_memory_for_tests()),
        Arc::new(Mutex::new(all)),
        roots,
        Arc::new(Acting::in_memory(true)),
        room.clone(),
        None,
    ));
    let inbox = InboxOps::new(tmp.path("inbox"), room.clone());
    let consent = ConsentOps::with_clock(
        Arc::new(ConsentStore::in_memory_for_tests()),
        room,
        Some(inbox),
        Some(Events::fixed(Arc::new(MemorySink::new()), Salt([3; 32]))),
        Arc::new(crate::acting_ops::now_ms),
    );
    consent.start();
    ops.set_consent(&consent);
    Rig {
        _tmp: tmp,
        ops,
        consent,
    }
}

impl Rig {
    fn plant(&self, id: &str, text: &str) -> String {
        self.ops
            .call(&app(), ops::SESSION_SEND, &json!({"id": id, "text": text}))
            .unwrap();
        self.rows(id).last().unwrap().id.clone()
    }

    fn rows(&self, session: &str) -> Vec<Row> {
        self.ops
            .store
            .list(Some(&self.ops.key_of(session)))
            .unwrap()
    }

    fn text(&self, id: &str) -> Option<String> {
        self.ops.store.get(id).unwrap().map(|r| r.text)
    }

    fn cards(&self) -> usize {
        self.consent.store().open_rows().unwrap().len()
    }

    fn agent(&self, op: &str, args: Value) -> Result<Value, ApiError> {
        self.ops.call(&agent_caller(), op, &args)
    }

    fn card_of(&self, reply: &Value) -> String {
        assert_eq!(reply["state"], "waiting", "{reply}");
        reply["request"]["id"].as_str().unwrap().to_string()
    }

    fn answer(&self, id: &str, allow: bool) -> Consent {
        self.consent.decide(id, allow, None, "mac", None).unwrap();
        self.consent.wait_for(id, Duration::from_secs(5)).unwrap()
    }
}

#[test]
fn own_session_changes_apply_free_with_no_card() {
    let r = rig("own");
    let _who = bind_identity(Some(verified(OWN)));
    let id = r.plant(OWN, "first draft");
    let out = r
        .agent(ops::OUTBOX_EDIT, json!({"id": id, "text": "second draft"}))
        .unwrap();
    assert_eq!(out["free"], json!(true), "{out}");
    assert_eq!(out["state"], "applied");
    assert_eq!(r.text(&id).as_deref(), Some("second draft"));
    let held = r
        .agent(ops::OUTBOX_HOLD, json!({"id": id, "on": true}))
        .unwrap();
    assert_eq!(held["free"], json!(true), "{held}");
    let gone = r
        .agent(ops::OUTBOX_DISCARD, json!({"session": OWN}))
        .unwrap();
    assert_eq!(gone["state"], "applied", "{gone}");
    assert!(r.rows(OWN).is_empty());
    assert_eq!(r.cards(), 0);
}

#[test]
fn another_sessions_message_opens_one_card_and_waits_for_yes() {
    let r = rig("other-yes");
    let _who = bind_identity(Some(verified(OWN)));
    let id = r.plant(OTHER, SECRET);
    let out = r
        .agent(
            ops::OUTBOX_EDIT,
            json!({"id": id, "text": "changed by an agent"}),
        )
        .unwrap();
    let card = r.card_of(&out);
    assert_eq!(r.cards(), 1);
    assert!(!out.to_string().contains(SECRET), "{out}");
    assert_eq!(r.text(&id).as_deref(), Some(SECRET));
    let done = r.answer(&card, true);
    assert_eq!(done.state.as_str(), "applied");
    assert_eq!(r.text(&id).as_deref(), Some("changed by an agent"));
}

#[test]
fn no_leaves_the_message_unchanged() {
    let r = rig("other-no");
    let _who = bind_identity(Some(verified(OWN)));
    let id = r.plant(OTHER, SECRET);
    let out = r.agent(ops::OUTBOX_REMOVE, json!({"id": id})).unwrap();
    let card = r.card_of(&out);
    let done = r.answer(&card, false);
    assert_eq!(done.state.as_str(), "denied");
    assert_eq!(r.text(&id).as_deref(), Some(SECRET));
}

#[test]
fn a_message_changed_since_the_card_refuses() {
    let r = rig("stale");
    let _who = bind_identity(Some(verified(OWN)));
    let id = r.plant(OTHER, SECRET);
    let out = r
        .agent(ops::OUTBOX_EDIT, json!({"id": id, "text": "agent text"}))
        .unwrap();
    let card = r.card_of(&out);
    r.ops
        .call(
            &app(),
            ops::OUTBOX_EDIT,
            &json!({"id": id, "text": "user text"}),
        )
        .unwrap();
    let done = r.answer(&card, true);
    assert_ne!(done.state.as_str(), "applied");
    assert_eq!(r.text(&id).as_deref(), Some("user text"));
}

#[test]
fn a_dry_run_opens_no_card() {
    let r = rig("dry");
    let _who = bind_identity(Some(verified(OWN)));
    let own = r.plant(OWN, "mine");
    let other = r.plant(OTHER, SECRET);
    let free = r
        .agent(ops::OUTBOX_REMOVE, json!({"id": own, "dryRun": true}))
        .unwrap();
    assert_eq!(free["free"], json!(true), "{free}");
    assert_eq!(free["dryRun"], json!(true));
    let asked = r
        .agent(
            ops::OUTBOX_EDIT,
            json!({"id": other, "text": "x", "dryRun": true}),
        )
        .unwrap();
    assert_eq!(asked["would"], "ask", "{asked}");
    assert!(!asked.to_string().contains(SECRET), "{asked}");
    assert_eq!(r.cards(), 0);
    assert_eq!(r.text(&own).as_deref(), Some("mine"));
    assert_eq!(r.text(&other).as_deref(), Some(SECRET));
}

#[test]
fn an_unverified_shell_is_refused() {
    let r = rig("shell");
    let _who = bind_identity(Some(shell("x")));
    let id = r.plant(OTHER, SECRET);
    let err = r.agent(ops::OUTBOX_REMOVE, json!({"id": id})).unwrap_err();
    assert!(format!("{err:?}").contains("no_session"), "{err:?}");
    assert_eq!(r.cards(), 0);
    assert_eq!(r.text(&id).as_deref(), Some(SECRET));
}

#[test]
fn discarding_another_sessions_queue_asks_and_removes_only_what_was_shown() {
    let r = rig("discard");
    let _who = bind_identity(Some(verified(OWN)));
    r.plant(OTHER, SECRET);
    r.plant(OTHER, "a second one");
    let out = r
        .agent(ops::OUTBOX_DISCARD, json!({"session": OTHER}))
        .unwrap();
    let card = r.card_of(&out);
    assert_eq!(r.cards(), 1);
    assert_eq!(r.rows(OTHER).len(), 2);
    let done = r.answer(&card, true);
    assert_eq!(done.state.as_str(), "applied");
    assert!(r.rows(OTHER).is_empty());
}
