use super::*;
use crate::acting::Acting;
use crate::acting_ops_tests::{app, row, sessions, FakeRoom};
use crate::consent_ops::ConsentOps;
use crate::consent_testkit::{agent_caller, shell, verified};
use crate::inbox_ops::InboxOps;
use crate::late_emit::Events;
use crate::limits_ops_tests::TempDir;
use notchling_engine::bridge::net::crypto::sha256_hex;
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
    pub ops: Arc<OutboxOps>,
    consent: Arc<ConsentOps>,
}

impl Drop for Rig {
    fn drop(&mut self) {
        self.consent.close();
    }
}

fn rig(tag: &str) -> Rig {
    rig_wired(tag, true)
}

fn rig_wired(tag: &str, wired: bool) -> Rig {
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
    if wired {
        ops.set_consent(&consent);
    }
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

    fn plant_by(&self, id: &str, text: &str, by: &str) -> String {
        self.ops
            .call(
                &app(),
                ops::SESSION_SEND,
                &json!({"id": id, "text": text, "by": by}),
            )
            .unwrap();
        self.rows(id).last().unwrap().id.clone()
    }

    fn open(&self) -> Vec<Consent> {
        self.consent.store().open_rows().unwrap()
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
    let id = r.plant_by(OWN, "first draft", OWN);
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
    let own = r.plant_by(OWN, "mine", OWN);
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

#[test]
fn an_agent_cannot_pass_extra_flags_free_or_on_a_card() {
    let r = rig("extra");
    let _who = bind_identity(Some(verified(OWN)));
    let own = r.plant_by(OWN, "mine", OWN);
    let other = r.plant(OTHER, SECRET);
    for (op, args) in [
        (ops::OUTBOX_REMOVE, json!({"id": own, "sent": true})),
        (ops::OUTBOX_RESEND, json!({"id": own, "resume": true})),
        (ops::OUTBOX_RESEND, json!({"id": other, "clear_box": true})),
        (ops::OUTBOX_REMOVE, json!({"id": other, "sent": true})),
        (
            ops::OUTBOX_EDIT,
            json!({"id": other, "text": "x", "from": SECRET}),
        ),
    ] {
        let err = r.agent(op, args.clone()).unwrap_err();
        assert!(
            format!("{err:?}").contains("extra_option"),
            "{op} {args} {err:?}"
        );
    }
    assert_eq!(r.cards(), 0);
    assert_eq!(r.text(&own).as_deref(), Some("mine"));
    let out = r.agent(ops::OUTBOX_REMOVE, json!({"id": other})).unwrap();
    r.card_of(&out);
    assert_eq!(r.open()[0].change["apply"]["args"], json!({"id": other}));
}

#[test]
fn a_message_the_user_queued_for_my_session_needs_a_card() {
    let r = rig("user-row");
    let _who = bind_identity(Some(verified(OWN)));
    let id = r.plant(OWN, "the user's words");
    let out = r
        .agent(ops::OUTBOX_EDIT, json!({"id": id, "text": "agent words"}))
        .unwrap();
    r.card_of(&out);
    assert!(out.get("free").is_none(), "{out}");
    assert_eq!(r.text(&id).as_deref(), Some("the user's words"));
    let gone = r
        .agent(ops::OUTBOX_DISCARD, json!({"session": OWN}))
        .unwrap();
    r.card_of(&gone);
    assert_eq!(r.cards(), 2);
    assert_eq!(r.rows(OWN).len(), 1);
    let sent = r.plant_by(OTHER, "sent by me", OWN);
    let free = r.agent(ops::OUTBOX_REMOVE, json!({"id": sent})).unwrap();
    assert_eq!(free["free"], json!(true), "{free}");
    assert!(r.text(&sent).is_none());
}

#[test]
fn an_edit_card_shows_the_whole_old_and_new_text() {
    let r = rig("full-text");
    let _who = bind_identity(Some(verified(OWN)));
    let old = format!("first line\n{}", "old words ".repeat(20));
    let new = format!("{}\nlast new line", "new words ".repeat(20));
    let id = r.plant(OTHER, &old);
    let out = r
        .agent(ops::OUTBOX_EDIT, json!({"id": id, "text": new}))
        .unwrap();
    r.card_of(&out);
    let facts = r.open()[0].facts.clone();
    let edit = facts
        .as_array()
        .unwrap()
        .iter()
        .find(|f| f["line"] == "consent-outbox-edit")
        .unwrap()
        .clone();
    assert_eq!(edit["args"]["old"], json!(old));
    assert_eq!(edit["args"]["new"], json!(new));
    assert!(!out.to_string().contains("old words"), "{out}");
}

#[test]
fn refusals_never_tell_whether_another_sessions_message_exists() {
    let r = rig("not-there");
    let _who = bind_identity(Some(verified(OWN)));
    let queued = r.plant(OTHER, SECRET);
    let missing = r
        .agent(ops::OUTBOX_REMOVE, json!({"id": "o-none"}))
        .unwrap_err();
    let not_again = r
        .agent(ops::OUTBOX_RESEND, json!({"id": queued}))
        .unwrap_err();
    let empty = r
        .agent(ops::OUTBOX_DISCARD, json!({"session": "job-a"}))
        .unwrap_err();
    let nowhere = r
        .agent(ops::OUTBOX_DISCARD, json!({"session": "no-such-session"}))
        .unwrap_err();
    for err in [&not_again, &empty, &nowhere] {
        assert_eq!(err.message, missing.message);
    }
    assert_eq!(r.cards(), 0);
}

#[test]
fn a_discard_card_never_tells_the_agent_how_many_messages_wait() {
    let r = rig("count");
    let _who = bind_identity(Some(verified(OWN)));
    for text in [SECRET, "two", "three"] {
        r.plant(OTHER, text);
    }
    let dry = r
        .agent(
            ops::OUTBOX_DISCARD,
            json!({"session": OTHER, "dryRun": true}),
        )
        .unwrap();
    assert!(!dry.to_string().contains("count"), "{dry}");
    let out = r
        .agent(ops::OUTBOX_DISCARD, json!({"session": OTHER}))
        .unwrap();
    r.card_of(&out);
    assert!(!out.to_string().contains("count"), "{out}");
    assert_eq!(r.open()[0].facts[0]["args"]["count"], "3");
}

#[test]
fn an_own_change_works_without_cards_wired() {
    let r = rig_wired("unwired", false);
    let _who = bind_identity(Some(verified(OWN)));
    let id = r.plant_by(OWN, "draft", OWN);
    let out = r
        .agent(ops::OUTBOX_EDIT, json!({"id": id, "text": "better"}))
        .unwrap();
    assert_eq!(out["free"], json!(true), "{out}");
    assert_eq!(r.text(&id).as_deref(), Some("better"));
}

#[test]
fn an_edit_refusal_is_the_same_whether_or_not_another_sessions_message_exists() {
    let r = rig("edit-leak");
    let _who = bind_identity(Some(verified(OWN)));
    let other = r.plant(OTHER, SECRET);
    for args in [
        json!({"text": " "}),
        json!({}),
        json!({"text": "x".repeat(MAX_TEXT + 1)}),
        json!({"text": "/chrome"}),
    ] {
        let mut missing = args.clone();
        missing["id"] = json!("o-none");
        let mut theirs = args.clone();
        theirs["id"] = json!(other);
        let a = r.agent(ops::OUTBOX_EDIT, missing).unwrap_err();
        let b = r.agent(ops::OUTBOX_EDIT, theirs).unwrap_err();
        assert_eq!(a.message, b.message, "{}", args["text"]);
    }
    assert_eq!(r.cards(), 0);
    assert_eq!(r.text(&other).as_deref(), Some(SECRET));
}

#[test]
fn without_cards_another_sessions_message_answers_not_yours() {
    let r = rig_wired("unwired-other", false);
    let _who = bind_identity(Some(verified(OWN)));
    let other = r.plant(OTHER, SECRET);
    let theirs = r
        .agent(ops::OUTBOX_REMOVE, json!({"id": other}))
        .unwrap_err();
    let missing = r
        .agent(ops::OUTBOX_REMOVE, json!({"id": "o-none"}))
        .unwrap_err();
    assert_eq!(theirs.message, missing.message);
    assert_eq!(r.text(&other).as_deref(), Some(SECRET));
}

#[test]
fn a_top_level_reason_is_accepted() {
    let r = rig("reason");
    let _who = bind_identity(Some(verified(OWN)));
    let other = r.plant(OTHER, SECRET);
    let out = r
        .agent(
            ops::OUTBOX_REMOVE,
            json!({"id": other, "reason": "tidy the queue"}),
        )
        .unwrap();
    r.card_of(&out);
    assert_eq!(r.cards(), 1);
}

#[test]
fn taking_back_refuses_a_message_whose_text_changed_since_the_card() {
    let r = rig("take-back");
    let id = r.plant(OTHER, SECRET);
    r.ops
        .call(
            &app(),
            ops::OUTBOX_EDIT,
            &json!({"id": id, "text": "user text"}),
        )
        .unwrap();
    let shown = sha256_hex(SECRET.as_bytes());
    let err = r.ops.take_back_shown(&id, &shown).unwrap_err();
    assert_eq!(err.message, CHANGED);
    assert_eq!(r.text(&id).as_deref(), Some("user text"));
    let now = sha256_hex("user text".as_bytes());
    assert!(r.ops.take_back_shown(&id, &now).unwrap());
    assert!(r.text(&id).is_none());
}

#[test]
fn a_message_the_user_rewrote_needs_a_card_even_if_i_queued_it() {
    let r = rig("rewrote");
    let _who = bind_identity(Some(verified(OWN)));
    let id = r.plant_by(OWN, "my words", OWN);
    r.ops
        .call(
            &app(),
            ops::OUTBOX_EDIT,
            &json!({"id": id, "text": "the user's words"}),
        )
        .unwrap();
    let out = r
        .agent(ops::OUTBOX_EDIT, json!({"id": id, "text": "mine again"}))
        .unwrap();
    r.card_of(&out);
    assert_eq!(r.text(&id).as_deref(), Some("the user's words"));
}

#[test]
fn a_user_edit_that_fails_leaves_the_message_mine() {
    let r = rig("rewrite-fails");
    let _who = bind_identity(Some(verified(OWN)));
    let id = r.plant_by(OWN, "my words", OWN);
    assert!(r
        .ops
        .call(
            &app(),
            ops::OUTBOX_EDIT,
            &json!({"id": id, "text": "the user's words", "from": "older words"}),
        )
        .is_err());
    let out = r
        .agent(ops::OUTBOX_EDIT, json!({"id": id, "text": "mine again"}))
        .unwrap();
    assert_eq!(out["free"], json!(true), "{out}");
    assert_eq!(r.text(&id).as_deref(), Some("mine again"));
}

#[test]
fn an_approved_resend_never_sends_an_old_command_as_text() {
    let r = rig("old-command");
    let _who = bind_identity(Some(verified(OWN)));
    let id = r.plant("codex:t1", "hello");
    r.ops.store.edit(&id, "/review", 1).unwrap();
    let unsure = r.ops.store.set_state(
        &id,
        &[State::Queued],
        State::Unsure,
        Some(Why::NotFound),
        None,
        2,
    );
    assert!(unsure.unwrap());
    let out = r.agent(ops::OUTBOX_RESEND, json!({"id": id})).unwrap();
    let done = r.answer(&r.card_of(&out), true);
    assert_eq!(done.state.as_str(), "failed");
    let kept = r.ops.store.get(&id).unwrap().unwrap();
    assert_eq!(kept.state, State::Unsure);
}

#[path = "grants_tests.rs"]
mod grants_tests;
