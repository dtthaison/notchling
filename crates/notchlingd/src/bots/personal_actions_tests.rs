use super::*;
use notchling_engine::bots::personal::action_ledger::Sender;
use notchling_engine::bots::personal::actions::{Action, Verdict, CARD_TIMEOUT_MS, DAY_MS};
use notchling_local_api::ClientKind;
use std::sync::atomic::{AtomicI64, AtomicUsize, Ordering};

struct Fake(AtomicUsize);

impl Sender for Fake {
    fn send(&self, _a: &Action) -> Result<String, String> {
        self.0.fetch_add(1, Ordering::SeqCst);
        Ok("sent-1".into())
    }
}

struct Rig {
    ops: Arc<PersonalOps>,
    clock: Arc<AtomicI64>,
    sent: Arc<Fake>,
}

const START: i64 = 1_800_000_000_000;

fn rig(dir: &std::path::Path) -> Rig {
    rig_with(dir, true)
}

fn rig_with(dir: &std::path::Path, bind: bool) -> Rig {
    let clock = Arc::new(AtomicI64::new(START));
    let read = clock.clone();
    let (spawn, _) = held();
    let ops = PersonalOps::new(
        dir.to_path_buf(),
        Arc::new(BotStore::open(dir).expect("store")),
        SwitchFlag::in_memory("bots", "Bots are off.", true),
        Arc::new(move || read.load(Ordering::SeqCst)),
        spawn,
    );
    ops.call(&app(), ops::BOTS_PERSONAL_INSTALL, &json!({}))
        .expect("install");
    ops.bind_who(Arc::new(|_| Some(PERSONAL_ID.to_string())));
    let sent = Arc::new(Fake(AtomicUsize::new(0)));
    if bind {
        ops.bind_sender(sent.clone());
    }
    Rig { ops, clock, sent }
}

impl Rig {
    fn after_shadow(&self) {
        self.clock.fetch_add(8 * DAY_MS, Ordering::SeqCst);
    }

    fn sends(&self) -> usize {
        self.sent.0.load(Ordering::SeqCst)
    }
}

fn agent_caller() -> Caller {
    Caller {
        tier: Tier::Agent,
        client: ClientKind::Node,
        peer: None,
        pid: Some(7),
    }
}

fn mail(run: &str) -> Value {
    json!({
        "bot": "assistant",
        "run": run,
        "tool": "gmail.send",
        "class": "send",
        "target": "ann@example.com",
        "plan": "Answer Ann with the time.",
        "chat": "c1",
        "writer": "claude-sonnet",
        "payload": {"kind": "mail", "to": ["ann@example.com"], "subject": "Hi", "body": "At 3."},
    })
}

fn sha(out: &Value) -> Value {
    out["action"]["payloadSha256"].clone()
}

fn propose(r: &Rig, caller: &Caller, args: &Value) -> Value {
    r.ops
        .call(caller, ops::BOTS_ACTION_PROPOSE, args)
        .expect("propose")
}

#[test]
fn an_agent_cannot_call_bots_action_decide() {
    let d = root();
    let r = rig(&d.0);
    assert_eq!(r.ops.spec(ops::BOTS_ACTION_DECIDE), Some(OpSpec::APP));
    r.after_shadow();
    let id = propose(&r, &app(), &mail("run-1"))["action"]["id"]
        .as_str()
        .expect("id")
        .to_string();
    let e = r
        .ops
        .call(
            &agent_caller(),
            ops::BOTS_ACTION_DECIDE,
            &json!({"bot": "assistant", "id": id, "answer": "allow_once"}),
        )
        .expect_err("agent");
    assert_eq!(reason(&e), Some("user_only"));
    assert_eq!(r.sends(), 0);
}

#[test]
fn an_agent_started_send_is_a_draft_and_never_sent() {
    let d = root();
    let r = rig(&d.0);
    r.after_shadow();
    let out = propose(&r, &agent_caller(), &mail("run-1"));
    assert_eq!(out["action"]["state"], "draft");
    assert_eq!(out["action"]["initiator"], "agent");
    assert!(out["action"].get("payload").is_none());
    let mut m = mail("run-2");
    m["initiator"] = json!("routine");
    let routine = propose(&r, &app(), &m);
    assert_eq!(routine["action"]["state"], "draft");
    assert_eq!(routine["action"]["why"], "unwatched");
    assert_eq!(r.sends(), 0);
}

#[test]
fn the_shadow_week_makes_an_owner_send_a_draft() {
    let d = root();
    let r = rig(&d.0);
    let out = propose(&r, &app(), &mail("run-1"));
    assert_eq!(out["action"]["state"], "draft");
    assert_eq!(out["action"]["why"], "shadow");
    assert_eq!(out["action"]["level"], "watch");
}

#[test]
fn an_allowed_card_sends_once_and_a_replay_sends_nothing() {
    let d = root();
    let r = rig(&d.0);
    r.after_shadow();
    let out = propose(&r, &app(), &mail("run-1"));
    assert_eq!(out["action"]["state"], "pending");
    assert_eq!(out["action"]["payload"]["subject"], "Hi");
    let id = out["action"]["id"].as_str().expect("id").to_string();
    let blind = r
        .ops
        .call(
            &app(),
            ops::BOTS_ACTION_DECIDE,
            &json!({"bot": "assistant", "id": id, "answer": "allow_once"}),
        )
        .expect_err("no sha");
    assert_eq!(reason(&blind), Some("stale"));
    let decided = r
        .ops
        .call(
            &app(),
            ops::BOTS_ACTION_DECIDE,
            &json!({"bot": "assistant", "id": id, "answer": "allow_once", "expectedSha256": sha(&out)}),
        )
        .expect("decide");
    assert_eq!(decided["action"]["state"], "sent");
    let again = propose(&r, &app(), &mail("run-1"));
    assert_eq!(again["replayed"], true);
    assert_eq!(again["action"]["id"], json!(id));
    let twice = r
        .ops
        .call(
            &app(),
            ops::BOTS_ACTION_DECIDE,
            &json!({"bot": "assistant", "id": id, "answer": "allow_once", "expectedSha256": sha(&out)}),
        )
        .expect_err("closed");
    assert_eq!(reason(&twice), Some("not_open"));
    assert_eq!(r.sends(), 1);
}

#[test]
fn the_loop_sweep_turns_a_timed_out_card_into_a_draft() {
    let d = root();
    let r = rig(&d.0);
    r.after_shadow();
    propose(&r, &app(), &mail("run-1"));
    let now = r.clock.load(Ordering::SeqCst);
    assert_eq!(r.ops.actions_sweep(now), 0);
    assert_eq!(r.ops.actions_sweep(now + CARD_TIMEOUT_MS), 1);
    assert_eq!(r.ops.actions_sweep(now + CARD_TIMEOUT_MS), 0);
    let listed = r
        .ops
        .call(&app(), ops::BOTS_ACTIONS, &json!({"bot": "assistant"}))
        .expect("list");
    assert_eq!(listed["actions"][0]["state"], "draft");
    assert_eq!(r.sends(), 0);
}

#[test]
fn a_timed_out_card_leaves_a_draft_in_the_list() {
    let d = root();
    let r = rig(&d.0);
    r.after_shadow();
    propose(&r, &app(), &mail("run-1"));
    r.clock.fetch_add(CARD_TIMEOUT_MS, Ordering::SeqCst);
    let listed = r
        .ops
        .call(
            &app(),
            ops::BOTS_ACTIONS,
            &json!({"bot": "assistant", "pending": true}),
        )
        .expect("list");
    let a = &listed["actions"][0];
    assert_eq!(a["state"], "draft");
    assert_eq!(a["why"], "timed_out");
    assert_eq!(a["payload"]["body"], "At 3.");
    assert_eq!(r.sends(), 0);
}

#[test]
fn three_denials_in_a_row_pause_the_bot() {
    let d = root();
    let r = rig(&d.0);
    r.after_shadow();
    let mut last = Value::Null;
    for i in 0..3 {
        let id = propose(&r, &app(), &mail(&format!("run-{i}")))["action"]["id"]
            .as_str()
            .expect("id")
            .to_string();
        last = r
            .ops
            .call(
                &app(),
                ops::BOTS_ACTION_DECIDE,
                &json!({"bot": "assistant", "id": id, "answer": "deny"}),
            )
            .expect("deny");
    }
    assert_eq!(last["paused"], true);
    let e = r
        .ops
        .call(&app(), ops::BOTS_ACTION_PROPOSE, &mail("run-9"))
        .expect_err("paused");
    assert_eq!(reason(&e), Some("bot_paused"));
}

#[test]
fn an_always_grant_sends_the_next_matching_owner_send_without_a_card() {
    let d = root();
    let r = rig(&d.0);
    r.after_shadow();
    let first = propose(&r, &app(), &mail("run-1"));
    let seen = sha(&first);
    let id = first["action"]["id"].as_str().expect("id").to_string();
    let too_long = r
        .ops
        .call(
            &app(),
            ops::BOTS_ACTION_DECIDE,
            &json!({"bot": "assistant", "id": id, "answer": "always", "target": "*@example.com", "days": 30}),
        )
        .expect_err("days");
    assert!(too_long.message.contains("bots.action.decide"));
    let decided = r
        .ops
        .call(
            &app(),
            ops::BOTS_ACTION_DECIDE,
            &json!({"bot": "assistant", "id": id, "answer": "always", "target": "*@example.com", "days": 7, "expectedSha256": seen}),
        )
        .expect("always");
    let grant = decided["grant"]["id"].as_str().expect("grant").to_string();
    let next = propose(&r, &app(), &mail("run-2"));
    assert_eq!(next["action"]["state"], "sent");
    assert_eq!(next["action"]["grant"], json!(grant));
    let agent_next = propose(&r, &agent_caller(), &mail("run-3"));
    assert_eq!(agent_next["action"]["state"], "draft");
    r.ops
        .call(
            &agent_caller(),
            ops::BOTS_ACTION_GRANT_REVOKE,
            &json!({"bot": "assistant", "id": grant}),
        )
        .expect("revoke");
    let after = propose(&r, &app(), &mail("run-4"));
    assert_eq!(after["action"]["state"], "pending");
    assert_eq!(r.sends(), 2);
}

#[test]
fn a_judge_of_the_writers_family_is_dropped_and_never_approves() {
    let d = root();
    let r = rig(&d.0);
    r.ops.bind_judge(Arc::new(|a: &Action| {
        let (judge, family) = if a.run == "run-same" {
            ("claude-opus", "anthropic")
        } else {
            ("gpt-6", "openai")
        };
        Some(Verdict {
            judge: judge.into(),
            family: family.into(),
            issues: 2,
            notes: vec![],
            payload_sha256: a.payload_sha256.clone(),
        })
    }));
    let routine = |run: &str| {
        let mut m = mail(run);
        m["initiator"] = json!("routine");
        m
    };
    let same = propose(&r, &app(), &routine("run-same"));
    assert_eq!(same["action"]["judged"], false);
    assert_eq!(same["action"]["state"], "draft");
    let other = propose(&r, &app(), &routine("run-other"));
    assert_eq!(other["action"]["judged"], true);
    assert_eq!(other["action"]["verdict"]["issues"], 2);
    assert_eq!(other["action"]["state"], "draft");
    assert_eq!(r.sends(), 0);
}

#[test]
fn a_tainted_or_private_draft_is_never_shown_to_the_judge() {
    let d = root();
    let r = rig(&d.0);
    let asked = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let seen = asked.clone();
    r.ops.bind_judge(Arc::new(move |a: &Action| {
        seen.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        Some(Verdict {
            judge: "gpt-6".into(),
            family: "openai".into(),
            issues: 0,
            notes: vec![],
            payload_sha256: a.payload_sha256.clone(),
        })
    }));
    for (run, flag) in [("run-t", "tainted"), ("run-p", "private")] {
        let mut m = mail(run);
        m["initiator"] = json!("routine");
        m[flag] = json!(true);
        let out = propose(&r, &app(), &m);
        assert_eq!(out["action"]["judged"], false, "{flag}");
        assert_eq!(out["action"]["state"], "draft", "{flag}");
    }
    assert_eq!(asked.load(std::sync::atomic::Ordering::SeqCst), 0);
}

#[test]
fn a_send_with_no_plan_is_refused() {
    let d = root();
    let r = rig(&d.0);
    let mut m = mail("run-1");
    m["plan"] = json!("");
    let e = r
        .ops
        .call(&app(), ops::BOTS_ACTION_PROPOSE, &m)
        .expect_err("plan");
    assert_eq!(reason(&e), Some("plan_needed"));
}

#[test]
fn the_phone_answers_a_card_but_never_sets_a_standing_grant() {
    let d = root();
    let r = rig(&d.0);
    r.after_shadow();
    let card = propose(&r, &app(), &mail("run-phone"));
    let id = card["action"]["id"].clone();
    let chat = crate::bridge_bots::call(
        Some(&r.ops),
        "bots.actionDecide",
        &json!({"bot": "assistant", "actionId": id, "answer": "allow_chat", "expectedSha256": sha(&card)}),
    );
    assert!(chat.is_err());
    let always = crate::bridge_bots::call(
        Some(&r.ops),
        "bots.actionDecide",
        &json!({"bot": "assistant", "actionId": id, "answer": "always", "target": "*@example.com", "days": 7}),
    );
    assert!(always.is_err());
    assert_eq!(r.sends(), 0);
    let listed =
        crate::bridge_bots::call(Some(&r.ops), "bots.actions", &json!({"bot": "assistant"}))
            .expect("list");
    assert_eq!(listed["actions"][0]["actionClass"], "send");
    assert_eq!(listed["actions"][0]["payload"]["kind"], "mail");
    let once = crate::bridge_bots::call(
        Some(&r.ops),
        "bots.actionDecide",
        &json!({"bot": "assistant", "actionId": id, "answer": "allow_once", "expectedSha256": sha(&card)}),
    )
    .expect("allow once");
    assert_eq!(once["action"]["state"], "sent");
    assert_eq!(r.sends(), 1);
    let grants = r
        .ops
        .call(&app(), ops::BOTS_ACTIONS, &json!({"bot": "assistant"}))
        .expect("list");
    assert_eq!(grants["grants"].as_array().map(Vec::len), Some(0));
}

#[test]
fn a_waiting_card_raises_an_inbox_row_that_opens_the_actions_tab() {
    let d = root();
    let r = rig(&d.0);
    r.after_shadow();
    let told: Arc<std::sync::Mutex<Vec<crate::bots_personal_ops::runner::BotNotice>>> =
        Arc::default();
    let sink = told.clone();
    r.ops
        .bind_notify(Arc::new(move |n| sink.lock().expect("told").push(n)));
    propose(&r, &app(), &mail("run-row"));
    let mut routine = mail("run-quiet");
    routine["initiator"] = json!("routine");
    propose(&r, &app(), &routine);
    let told = told.lock().expect("told");
    assert_eq!(told.len(), 1);
    let item = crate::bots_personal_wire::notice_item(&told[0]);
    assert_eq!(item.open, Some(json!({"bot_actions": "assistant"})));
    assert_eq!(item.actions[0].id, notchling_engine::inbox::ActionId::Open);
}

#[cfg(unix)]
mod through_broker {
    use super::*;
    use crate::bots_broker::tests::{Fake as FakeMcp, FAKE};
    use crate::bots_broker::{Broker, SecretSource};
    use notchling_engine::bots::personal::connectors::{Connector, ToolClass};
    use notchling_engine::bots::personal::secrets::{SecretBook, ShareRequest};

    static OUTBOX: Connector = Connector {
        id: "outbox",
        program: "outbox-mcp",
        args: &[],
        package: "outbox-mcp@0.0.0",
        secret_var: "NOTION_TOKEN",
        hosts: &[],
        private: true,
        read_only: false,
        tools: &[("send_mail", ToolClass::Send)],
    };

    struct Token;

    impl SecretSource for Token {
        fn value(&self, entry: &str) -> Option<String> {
            entry
                .ends_with("-assistant")
                .then(|| "tok_PLANTED_outbox_91".to_string())
        }
    }

    fn broker(dir: &std::path::Path) -> Arc<Broker> {
        std::fs::create_dir_all(dir).expect("dir");
        let script = dir.join("fake-mcp.sh");
        std::fs::write(&script, FAKE).expect("script");
        let broker = Broker::new(
            dir.join("secrets.json"),
            Arc::new(Token),
            Arc::new(FakeMcp { script }),
            Arc::new(|| 1_000),
        )
        .with_deadline(std::time::Duration::from_secs(5))
        .with_connectors(vec![&OUTBOX]);
        for (id, connector) in [("s1", "outbox"), ("s2", "gmail")] {
            broker
                .change_book(|b: &mut SecretBook| {
                    b.request_share(ShareRequest {
                        id: id.to_string(),
                        entry: format!("{connector}-assistant"),
                        organization: PERSONAL_ID.to_string(),
                        bot: "assistant".to_string(),
                        connector: connector.to_string(),
                        days: 14,
                        machines: Vec::new(),
                        owner_turns_only: false,
                        at_ms: 0,
                    })
                    .expect("request");
                    b.allow(id, "card-1", 20, 14, 0).expect("allow");
                })
                .expect("book");
        }
        Arc::new(broker)
    }

    fn ops(dir: &std::path::Path, broker: Arc<Broker>) -> (Arc<PersonalOps>, Arc<AtomicI64>) {
        let clock = Arc::new(AtomicI64::new(START + 8 * DAY_MS));
        let read = clock.clone();
        let (spawn, _) = held();
        let ops = PersonalOps::new(
            dir.to_path_buf(),
            Arc::new(BotStore::open(dir).expect("store")),
            SwitchFlag::in_memory("bots", "Bots are off.", true),
            Arc::new(move || read.load(Ordering::SeqCst)),
            spawn,
        );
        clock.store(START, Ordering::SeqCst);
        ops.call(&app(), ops::BOTS_PERSONAL_INSTALL, &json!({}))
            .expect("install");
        clock.store(START + 8 * DAY_MS, Ordering::SeqCst);
        ops.bind_who(Arc::new(|_| Some(PERSONAL_ID.to_string())));
        ops.bind_broker(broker);
        (ops, clock)
    }

    fn decide_once(ops: &PersonalOps, card: &Value) -> Value {
        ops.call(
            &app(),
            ops::BOTS_ACTION_DECIDE,
            &json!({"bot": "assistant", "id": card["action"]["id"], "answer": "allow_once", "expectedSha256": sha(card)}),
        )
        .expect("decide")
    }

    #[test]
    fn an_allowed_card_sends_through_the_connector_once_and_a_read_only_one_refuses() {
        let d = root();
        let (ops, _clock) = ops(&d.0, broker(&d.0.join("broker")));
        let mut m = mail("run-out");
        m["tool"] = json!("outbox.send_mail");
        let card = propose_with(&ops, &m);
        assert_eq!(card["action"]["state"], "pending");
        let sent = decide_once(&ops, &card);
        assert_eq!(sent["action"]["state"], "sent", "{sent}");
        let again = propose_with(&ops, &m);
        assert_eq!(again["replayed"], true);
        assert_eq!(again["action"]["state"], "sent");
        let mut g = mail("run-gmail");
        g["tool"] = json!("gmail.send_email");
        let card = propose_with(&ops, &g);
        let failed = decide_once(&ops, &card);
        assert_eq!(failed["action"]["state"], "failed");
        assert_eq!(failed["action"]["why"], "connector_read_only");
    }

    #[test]
    fn a_declared_class_below_the_connectors_class_is_refused() {
        let d = root();
        let (ops, _clock) = ops(&d.0, broker(&d.0.join("broker")));
        let mut m = mail("run-low");
        m["tool"] = json!("outbox.send_mail");
        m["class"] = json!("draft");
        let e = ops
            .call(&agent_caller(), ops::BOTS_ACTION_PROPOSE, &m)
            .expect_err("low");
        assert_eq!(reason(&e), Some("class_too_low"));
    }

    #[test]
    fn the_broker_card_stands_only_for_a_recorded_answer() {
        use crate::bots_action_sender::BrokerSender;
        use notchling_engine::bots::personal::action_ledger::{ledger_path, Ledger, Sender};
        let d = root();
        let b = broker(&d.0.join("broker"));
        let (ops, _clock) = ops(&d.0, b.clone());
        let mut m = mail("run-raw");
        m["tool"] = json!("outbox.send_mail");
        let card = propose_with(&ops, &m);
        let id = card["action"]["id"].as_str().expect("id");
        let l = Ledger::open(ledger_path(&d.0, PERSONAL_ID, "assistant")).expect("ledger");
        let raw = l.get(id).expect("action");
        let sender = BrokerSender {
            broker: b,
            organization: PERSONAL_ID.to_string(),
            bot: "assistant".to_string(),
        };
        assert_eq!(sender.send(&raw).err().as_deref(), Some("needs_card"));
    }

    fn propose_with(ops: &PersonalOps, args: &Value) -> Value {
        ops.call(&app(), ops::BOTS_ACTION_PROPOSE, args)
            .expect("propose")
    }
}

#[test]
fn reading_the_actions_writes_nothing() {
    use notchling_engine::bots::personal::action_ledger::{ledger_path, Ledger};
    let d = root();
    let r = rig(&d.0);
    r.after_shadow();
    propose(&r, &app(), &mail("run-1"));
    let rows = || {
        Ledger::open(ledger_path(&d.0, PERSONAL_ID, "assistant"))
            .expect("ledger")
            .rows()
            .len()
    };
    let before = rows();
    r.clock.fetch_add(CARD_TIMEOUT_MS, Ordering::SeqCst);
    let listed = r
        .ops
        .call(
            &agent_caller(),
            ops::BOTS_ACTIONS,
            &json!({"bot": "assistant"}),
        )
        .expect("list");
    assert_eq!(listed["actions"][0]["state"], "draft");
    assert_eq!(rows(), before);
}

#[test]
fn an_agent_cannot_lower_the_class_of_a_send() {
    let d = root();
    let r = rig(&d.0);
    r.after_shadow();
    let mut m = mail("run-1");
    m["class"] = json!("draft");
    let e = r
        .ops
        .call(&agent_caller(), ops::BOTS_ACTION_PROPOSE, &m)
        .expect_err("low");
    assert_eq!(reason(&e), Some("class_too_low"));
    assert_eq!(r.sends(), 0);
}

#[test]
fn a_send_cut_off_by_a_restart_becomes_failed_unknown_with_an_inbox_row() {
    use notchling_engine::bots::personal::action_ledger::{begin, ledger_path, Ledger};
    let d = root();
    let r = rig(&d.0);
    r.after_shadow();
    let told: Arc<std::sync::Mutex<Vec<crate::bots_personal_ops::runner::BotNotice>>> =
        Arc::default();
    let sink = told.clone();
    r.ops
        .bind_notify(Arc::new(move |n| sink.lock().expect("told").push(n)));
    let card = propose(&r, &app(), &mail("run-1"));
    let id = card["action"]["id"].as_str().expect("id").to_string();
    let mut l = Ledger::open(ledger_path(&d.0, PERSONAL_ID, "assistant")).expect("ledger");
    let a = l.get(&id).expect("action");
    begin(&mut l, a, START).expect("begin");
    told.lock().expect("told").clear();
    assert_eq!(r.ops.recover_actions(START + 9 * DAY_MS), 1);
    let rows = told.lock().expect("told");
    assert_eq!(rows.len(), 1);
    assert!(rows[0]
        .id
        .starts_with(crate::bots_personal_ops::ACTION_NOTICE));
    drop(rows);
    let listed = r
        .ops
        .call(&app(), ops::BOTS_ACTIONS, &json!({"bot": "assistant"}))
        .expect("list");
    assert_eq!(listed["actions"][0]["state"], "failed");
    assert_eq!(listed["actions"][0]["why"], "unknown");
    let retried = r
        .ops
        .call(
            &app(),
            ops::BOTS_ACTION_DECIDE,
            &json!({"bot": "assistant", "id": id, "answer": "retry", "expectedSha256": sha(&card)}),
        )
        .expect("retry");
    assert_eq!(retried["action"]["state"], "sent");
    assert_eq!(r.sends(), 1);
}

struct Peeking {
    ops: std::sync::OnceLock<Arc<PersonalOps>>,
    free: AtomicUsize,
}

impl Sender for Peeking {
    fn send(&self, _a: &Action) -> Result<String, String> {
        let me = self.ops.get().cloned().ok_or("no ops")?;
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let _ = tx.send(
                me.call(&app(), ops::BOTS_ACTIONS, &json!({"bot": "assistant"}))
                    .is_ok(),
            );
        });
        if rx.recv_timeout(std::time::Duration::from_secs(5)) == Ok(true) {
            self.free.fetch_add(1, Ordering::SeqCst);
        }
        Ok("ok".into())
    }
}

#[test]
fn the_send_runs_outside_the_bot_lock() {
    let d = root();
    let r = rig_with(&d.0, false);
    r.after_shadow();
    let peek = Arc::new(Peeking {
        ops: std::sync::OnceLock::new(),
        free: AtomicUsize::new(0),
    });
    let _ = peek.ops.set(r.ops.clone());
    r.ops.bind_sender(peek.clone());
    let card = propose(&r, &app(), &mail("run-1"));
    r.ops
        .call(
            &app(),
            ops::BOTS_ACTION_DECIDE,
            &json!({"bot": "assistant", "id": card["action"]["id"], "answer": "allow_once", "expectedSha256": sha(&card)}),
        )
        .expect("decide");
    assert_eq!(peek.free.load(Ordering::SeqCst), 1);
}
