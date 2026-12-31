use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use notchling_work::bots::personal::home::homes_root;
use serde_json::{json, Value};

use super::pins_tests::{after, answered, pin, refused, say};
use crate::bots_broker::tests::{rig, Fake, Rig};
use crate::bots_broker::Broker;
use crate::bots_personal_brain::{DelegateBrain, Procs, Run};
use crate::bots_personal_ops::tests::{held, installed, ops_on, root, Root};
use crate::bots_personal_ops::PersonalOps;
use crate::bots_personal_wire::turn_sink;
use notchling_work::bots::personal::secrets::ShareRequest;

const ORG: &str = "personal";
const BOT: &str = "assistant";

type Ran = (String, Option<String>, bool);

struct Machine {
    root: Root,
    rig: Rig,
    answers: Arc<Mutex<HashMap<String, Value>>>,
    ran: Arc<Mutex<Vec<Ran>>>,
}

struct Daemon {
    ops: Arc<PersonalOps>,
    broker: Arc<Broker>,
}

fn machine() -> Machine {
    let (root, rig) = (root(), rig());
    let _ = installed(&root.0, held().0);
    rig.broker
        .change_book(|b| {
            b.request_share(ShareRequest {
                id: "s1".into(),
                entry: "gmail-assistant".into(),
                organization: ORG.into(),
                bot: BOT.into(),
                connector: "gmail".into(),
                days: 90,
                machines: Vec::new(),
                owner_turns_only: false,
                at_ms: 0,
            })
            .expect("request");
            b.allow("s1", "card-1", 20, 90, 0).expect("allow");
        })
        .expect("book");
    Machine {
        root,
        rig,
        answers: Arc::default(),
        ran: Arc::default(),
    }
}

fn read_mail(broker: &Broker) {
    broker
        .gateway_call(960, ORG, BOT, "gmail", "read_email", json!({}))
        .expect("read mail");
}

fn reads_mail(session: &str) -> Value {
    let mut answer = answered(session);
    answer["mail"] = json!(true);
    answer
}

impl Machine {
    fn broker(&self) -> Arc<Broker> {
        let script = self.rig.data.with_file_name("fake-mcp.sh");
        let broker = Broker::new(
            self.rig.broker.book_path().to_path_buf(),
            self.rig.broker.source().clone(),
            Arc::new(Fake { script }),
            Arc::new(|| 1_000),
        );
        Arc::new(broker.with_deadline(Duration::from_secs(5)))
    }

    fn daemon(&self) -> Daemon {
        let broker = self.broker();
        let ops = ops_on(&self.root.0, true, held().0);
        let (answers, ran) = (self.answers.clone(), self.ran.clone());
        let seen = broker.clone();
        let run: Run = Arc::new(move |args: &[String], _: &(dyn Fn(u32) + Sync)| {
            let account = after(args, "--account").unwrap_or_default();
            let answer = answers.lock().expect("answers")[&account].clone();
            if !answer["error"].is_object() {
                let tainted = seen.turn_marks(ORG, BOT).tainted;
                let session = after(args, "--session");
                ran.lock().expect("ran").push((account, session, tainted));
            }
            if answer["mail"] == true {
                read_mail(&seen);
            }
            Ok(answer.to_string())
        });
        let brain = DelegateBrain::new(run, Procs::default(), self.root.0.join("prompts"));
        ops.bind_spawner(Arc::new(brain.with_turns(turn_sink(broker.clone()))));
        pin(&ops, &["home", "work"]);
        Daemon { ops, broker }
    }

    fn turn(&self, daemon: &Daemon, home: Value, work: Value) -> Value {
        *self.answers.lock().expect("answers") =
            HashMap::from([("home".to_string(), home), ("work".to_string(), work)]);
        let turn = say(&daemon.ops);
        daemon.broker.stop_bot(ORG, BOT);
        turn
    }

    fn ran(&self) -> Vec<Ran> {
        self.ran.lock().expect("ran").drain(..).collect()
    }
}

fn ran(account: &str, session: Option<&str>, tainted: bool) -> Ran {
    (account.into(), session.map(String::from), tainted)
}

#[test]
fn a_refused_pin_leaves_the_session_the_next_one_resumes_tainted() {
    for restart in [false, true] {
        for refusal in ["limit_reached", "signed_out"] {
            let m = machine();
            let mut daemon = m.daemon();
            let first = m.turn(&daemon, refused(refusal), reads_mail("s-work"));
            assert_eq!(first["state"], "answered", "{first}");
            if restart {
                daemon = m.daemon();
            }
            for _ in 0..2 {
                m.turn(&daemon, refused(refusal), answered("s-work"));
            }
            assert_eq!(
                m.ran(),
                [
                    ran("work", None, false),
                    ran("work", Some("s-work"), true),
                    ran("work", Some("s-work"), true),
                ],
                "{refusal}, restart: {restart}"
            );
        }
    }
}

#[test]
fn a_new_session_takes_the_taint_away_only_once_it_exists() {
    for restart in [false, true] {
        let m = machine();
        let mut daemon = m.daemon();
        let full = || refused("limit_reached");
        let broken = json!({"ok": false, "error": "It broke."});
        let turns = [
            (full(), reads_mail("s-work")),
            (broken, full()),
            (full(), answered("s-work")),
            (answered("s-home"), full()),
            (answered("s-home"), full()),
        ];
        for (home, work) in turns {
            m.turn(&daemon, home, work);
            if restart {
                daemon = m.daemon();
            }
        }
        assert_eq!(
            m.ran(),
            [
                ran("work", None, false),
                ran("home", None, false),
                ran("work", Some("s-work"), true),
                ran("home", None, false),
                ran("home", Some("s-home"), false),
            ],
            "restart: {restart}"
        );
    }
}

#[test]
fn a_daemon_that_dies_in_a_turn_or_cannot_tell_keeps_the_taint() {
    let m = machine();
    let home = homes_root(&m.root.0).join(ORG).join(BOT);
    let broker = m.broker();
    broker.begin_turn(&home, true, "claude", true);
    assert!(!m.broker().carried_taint(ORG, BOT));
    read_mail(&broker);
    broker.stop_bot(ORG, BOT);
    assert!(m.broker().carried_taint(ORG, BOT));
    assert!(!m.broker().carried_taint(ORG, "helper"));

    let other = machine();
    let marks = other.rig.data.join("bots").join("tainted");
    std::fs::write(marks, "").expect("a file where the folder goes");
    assert!(other.broker().carried_taint(ORG, BOT));
}
