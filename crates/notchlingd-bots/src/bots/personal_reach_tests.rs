use super::*;
use crate::bots_reach::tests::{
    dir, link, link_gated, link_with, maker, refusing, slow, whose, within, FleetReach,
};
use notchling_work::bots::personal::turns::Spawner;
use std::sync::atomic::Ordering as AtomicOrdering;

fn pinned_rig(
    tag: &str,
) -> (
    crate::bots_reach::tests::Dir,
    Arc<PersonalOps>,
    Arc<crate::bots_reach::tests::LinkFleet>,
    crate::setup_testkit::Cards,
) {
    let (d, ops, fleet, cards, _) = pinned_rig_with(tag, None);
    (d, ops, fleet, cards)
}

fn pinned_rig_with(
    tag: &str,
    brain: Option<Arc<dyn Spawner>>,
) -> (
    crate::bots_reach::tests::Dir,
    Arc<PersonalOps>,
    Arc<crate::bots_reach::tests::LinkFleet>,
    crate::setup_testkit::Cards,
    Jobs,
) {
    let d = dir();
    let (spawn, jobs) = held();
    let ops = installed(&d.0, spawn);
    ops.bind_who(Arc::new(|_| Some(PERSONAL_ID.to_string())));
    let cards = personal_cards(tag);
    ops.bind_consent(cards.consent.clone());
    let fleet = match brain {
        Some(brain) => link_with(&d.0, brain),
        None => link(&d.0, maker()),
    };
    ops.bind_reach(Arc::new(FleetReach(fleet.clone(), d.0.clone())));
    (d, ops, fleet, cards, jobs)
}

fn pin(ops: &PersonalOps) {
    ops.call(
        &app(),
        ops::BOTS_PIN,
        &json!({"bot": "assistant", "node": "m1"}),
    )
    .expect("pin");
}

fn media_count(ops: &PersonalOps) -> usize {
    let media = ops
        .call(&app(), ops::BOTS_MEDIA_LIST, &json!({"bot": "assistant"}))
        .expect("media");
    media["items"].as_array().map_or(0, Vec::len)
}

#[test]
fn stop_reaches_the_remote_run_and_its_outputs_stay_away() {
    let brain = slow();
    let (_d, ops, fleet, _cards, jobs) = pinned_rig_with("machine-stop", Some(brain.clone()));
    pin(&ops);
    ops.call(
        &app(),
        ops::BOTS_SAY,
        &json!({"bot": "assistant", "text": "go"}),
    )
    .expect("say");
    let job = jobs.lock().expect("jobs").pop().expect("job");
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        job();
        let _ = tx.send(());
    });
    within(10, {
        let brain = brain.clone();
        move || {
            while !brain.started.load(AtomicOrdering::SeqCst) {
                std::thread::sleep(std::time::Duration::from_millis(2));
            }
        }
    });
    ops.call(
        &app(),
        ops::BOTS_PERSONAL_STOP,
        &json!({"bot": "assistant"}),
    )
    .expect("stop");
    rx.recv_timeout(std::time::Duration::from_secs(10))
        .expect("the remote run ended");
    assert!(brain.stopped.load(AtomicOrdering::SeqCst));
    assert_eq!(media_count(&ops), 0);
    let left = fleet
        .member
        .call(crate::cluster_workspace::NODE_BOT_OUTBOX, &whose(), "mac")
        .expect("outbox");
    assert_eq!(left["files"], json!([]));
}

#[test]
fn outputs_left_by_a_failed_trip_come_home_on_the_sweep() {
    let (_d, ops, fleet, _cards) = pinned_rig("machine-retry");
    pin(&ops);
    crate::bots_reach::tests::fail(&fleet, crate::cluster_workspace::NODE_BOT_OUTBOX);
    let said = within(20, {
        let ops = ops.clone();
        move || {
            ops.call(
                &app(),
                ops::BOTS_SAY,
                &json!({"bot": "assistant", "text": "hello", "wait": true}),
            )
        }
    })
    .expect("say");
    assert_eq!(said["turn"]["reply"], "ran: hello");
    assert_eq!(media_count(&ops), 0);
    let listed = ops
        .call(&app(), ops::BOTS_PERSONAL_LIST, &json!({}))
        .expect("list");
    assert_eq!(listed["bots"][0]["reach"]["owed"], "m1", "{listed}");
    crate::bots_reach::tests::heal(&fleet);
    assert_eq!(ops.reach_sweep(2_000), 1);
    assert_eq!(media_count(&ops), 1);
}

#[test]
fn a_member_gone_before_the_start_falls_back_here_and_the_row_says_so() {
    let (_d, ops, fleet, _cards) = pinned_rig("machine-gone");
    pin(&ops);
    crate::bots_reach::tests::fail(&fleet, crate::cluster_workspace::NODE_BOT_START);
    within(20, {
        let ops = ops.clone();
        move || {
            ops.call(
                &app(),
                ops::BOTS_SAY,
                &json!({"bot": "assistant", "text": "hi", "wait": true}),
            )
        }
    })
    .expect("say here");
    let listed = ops
        .call(&app(), ops::BOTS_PERSONAL_LIST, &json!({}))
        .expect("list");
    let fell = &listed["bots"][0]["reach"]["fellBack"];
    assert_eq!(fell["node"], "m1", "{listed}");
    assert_eq!(fell["reason"], "unreachable");
}

#[test]
fn an_agent_pin_asks_on_a_card_and_only_a_marked_member_can_take_the_bot() {
    let (_d, ops, _fleet, cards) = pinned_rig("machine-pin");
    let unknown = ops
        .call(
            &agent(),
            ops::BOTS_PIN,
            &json!({"bot": "assistant", "node": "far"}),
        )
        .expect_err("not in org");
    assert_eq!(reason(&unknown), Some("no_machine"));
    let here = ops
        .call(
            &agent(),
            ops::BOTS_PIN,
            &json!({"bot": "assistant", "node": "mac"}),
        )
        .expect_err("this mac");
    assert_eq!(reason(&here), Some("this_mac"));
    let opened = ops
        .call(
            &agent(),
            ops::BOTS_PIN,
            &json!({"bot": "assistant", "node": "m1"}),
        )
        .expect("card");
    assert_eq!(opened["applied"], false);
    let before = ops
        .call(&agent(), ops::BOTS_WHERE, &json!({"bot": "assistant"}))
        .expect("where");
    assert_eq!(before["place"]["pinned"], Value::Null);
    allow(&ops, &cards.consent, &opened["card"]).expect("applied");
    let after = ops
        .call(&agent(), ops::BOTS_WHERE, &json!({"bot": "assistant"}))
        .expect("where");
    assert_eq!(after["place"]["node"], "m1");
    let unpinned = ops
        .call(
            &agent(),
            ops::BOTS_PIN,
            &json!({"bot": "assistant", "node": null}),
        )
        .expect("unpin is narrower");
    assert_eq!(unpinned["pinned"], Value::Null);
}

#[test]
fn a_pinned_bot_runs_on_its_member_and_its_outputs_come_home() {
    let (d, ops, fleet, _cards) = pinned_rig("machine-run");
    ops.call(
        &app(),
        ops::BOTS_PIN,
        &json!({"bot": "assistant", "node": "m1"}),
    )
    .expect("pin");
    let said = within(20, {
        let ops = ops.clone();
        move || {
            ops.call(
                &app(),
                ops::BOTS_SAY,
                &json!({"bot": "assistant", "text": "hello", "wait": true}),
            )
        }
    })
    .expect("say");
    assert_eq!(said["turn"]["reply"], "ran: hello", "{said}");
    let media = ops
        .call(&app(), ops::BOTS_MEDIA_LIST, &json!({"bot": "assistant"}))
        .expect("media");
    assert_eq!(media["items"].as_array().map(Vec::len), Some(1), "{media}");
    let left = fleet
        .member
        .call(crate::cluster_workspace::NODE_BOT_OUTBOX, &whose(), "mac")
        .expect("outbox");
    assert_eq!(left["files"], json!([]));
    assert!(d
        .0
        .join("member")
        .join("homes")
        .read_dir()
        .map(|mut r| r.next().is_none())
        .unwrap_or(true));
}

#[test]
fn an_offline_member_falls_back_to_this_mac_and_the_row_says_so() {
    let (_d, ops, fleet, _cards) = pinned_rig("machine-off");
    ops.call(
        &app(),
        ops::BOTS_PIN,
        &json!({"bot": "assistant", "node": "m1"}),
    )
    .expect("pin");
    fleet.down.store(true, AtomicOrdering::SeqCst);
    let listed = ops
        .call(&app(), ops::BOTS_PERSONAL_LIST, &json!({}))
        .expect("list");
    let place = &listed["bots"][0]["place"];
    assert_eq!(place["pinned"], "m1");
    assert_eq!(place["node"], Value::Null);
    assert_eq!(place["fallback"], "offline");
    let calls = fleet.calls.load(AtomicOrdering::SeqCst);
    let said = within(20, {
        let ops = ops.clone();
        move || {
            ops.call(
                &app(),
                ops::BOTS_SAY,
                &json!({"bot": "assistant", "text": "hi", "wait": true}),
            )
        }
    })
    .expect("say here");
    assert!(said["turn"].is_object());
    assert_eq!(
        fleet.calls.load(AtomicOrdering::SeqCst),
        calls,
        "no call goes to the member"
    );
}

#[test]
fn a_member_that_refuses_the_bot_raises_one_notice_per_reason() {
    let d = dir();
    let (spawn, _jobs) = held();
    let ops = installed(&d.0, spawn);
    ops.bind_who(Arc::new(|_| Some(PERSONAL_ID.to_string())));
    let cards = personal_cards("machine-refused");
    ops.bind_consent(cards.consent.clone());
    let fleet = link_gated(&d.0, maker(), refusing("bots_off"));
    ops.bind_reach(Arc::new(FleetReach(fleet.clone(), d.0.clone())));
    let told: Arc<Mutex<Vec<runner::BotNotice>>> = Arc::new(Mutex::new(Vec::new()));
    ops.bind_notify(Arc::new({
        let told = told.clone();
        move |n| told.lock().expect("told").push(n)
    }));
    pin(&ops);
    for text in ["one", "two"] {
        within(20, {
            let ops = ops.clone();
            move || {
                ops.call(
                    &app(),
                    ops::BOTS_SAY,
                    &json!({"bot": "assistant", "text": text, "wait": true}),
                )
            }
        })
        .expect("say here");
    }
    let told = told.lock().expect("told");
    assert_eq!(told.len(), 2);
    assert!(told
        .iter()
        .all(|n| n.id == "bot-reach:personal/assistant:bots_off"));
    assert!(told[0].title.contains("m1"), "{}", told[0].title);
    let listed = ops
        .call(&app(), ops::BOTS_PERSONAL_LIST, &json!({}))
        .expect("list");
    assert_eq!(listed["bots"][0]["reach"]["fellBack"]["reason"], "bots_off");
}

#[test]
fn a_turn_that_panics_leaves_no_remote_behind() {
    let (d, ops, _fleet, _cards) = pinned_rig("machine-panic");
    pin(&ops);
    let home = BotHome::new(&d.0, PERSONAL_ID, "assistant").expect("home");
    let placed = ops.spawner_for(&home, reach_ops::TURN_LIMIT);
    assert_eq!(ops.remote.count(), 1);
    let caught = std::panic::catch_unwind(std::panic::AssertUnwindSafe(move || {
        let _placed = placed;
        panic!("the turn fell over");
    }));
    assert!(caught.is_err());
    assert_eq!(ops.remote.count(), 0);
    let placed = ops.spawner_for(&home, reach_ops::TURN_LIMIT);
    drop(placed);
    assert_eq!(ops.remote.count(), 0);
}

#[cfg(unix)]
pub(crate) struct OldReach(
    pub(crate) Arc<crate::bots_reach::marks_tests::OldMachine>,
    pub(crate) std::path::PathBuf,
);

#[cfg(unix)]
impl crate::bots_reach::Reach for OldReach {
    fn members(&self, _: &str) -> Vec<notchling_work::bots::personal::reach::Member> {
        let status = crate::bots_checks::Fleet::status(self.0.as_ref());
        crate::bots_reach::members_of(&status, &["m1".to_string()])
    }

    fn spawner(&self, org: &str, node: &str, limit: std::time::Duration) -> Arc<dyn Spawner> {
        let far = crate::bots_reach::NodeSpawner::new(self.0.clone(), node, org, self.1.clone());
        Arc::new(
            far.with_poll(std::time::Duration::from_millis(1))
                .with_limit(limit),
        )
    }

    fn fleet(&self) -> Arc<dyn crate::bots_checks::Fleet> {
        self.0.clone()
    }
}

#[cfg(unix)]
#[test]
fn a_chat_an_older_machine_can_not_guard_goes_on_here_from_its_log_and_says_so() {
    use crate::bots_reach::marks_tests::{answer, OldMachine};
    let d = dir();
    let (spawn, _) = held();
    let ops = installed(&d.0, spawn);
    let old = OldMachine::new(answer());
    ops.bind_reach(Arc::new(OldReach(old.clone(), d.0.clone())));
    let answer_here = vec![
        BrainEvent::Accepted {
            session: Some("s-here".into()),
        },
        BrainEvent::Text("Here.".into()),
        BrainEvent::Done,
    ];
    let here = Arc::new(FakeSpawner::new(vec![answer_here; 4]));
    ops.bind_spawner(here.clone());
    let told: Arc<Mutex<Vec<runner::BotNotice>>> = Arc::default();
    let sink = told.clone();
    ops.bind_notify(Arc::new(move |n| sink.lock().expect("told").push(n)));
    pin(&ops);
    let say = |text: &'static str| {
        let ops = ops.clone();
        let args = json!({"bot": "assistant", "text": text, "wait": true});
        within(20, move || ops.call(&app(), ops::BOTS_SAY, &args)).expect("say")
    };
    assert_eq!(say("one")["turn"]["reply"], "Hi.");
    assert!(told.lock().expect("told").is_empty());
    let next = say("two");
    assert_eq!(next["turn"]["state"], "answered", "{next}");
    assert_eq!(next["turn"]["reply"], "Here.");
    assert_eq!(old.starts.lock().expect("starts").len(), 1);
    let prompts = here.sent();
    assert_eq!(prompts.len(), 1);
    assert!(prompts[0].0.contains("Hi."), "{}", prompts[0].0);
    assert_eq!(prompts[0].1, None);
    let notices = || -> Vec<String> {
        let told = told.lock().expect("told");
        told.iter().map(|n| n.id.clone()).collect()
    };
    let notice = "bot-reach:personal/assistant:marks_unknown";
    assert_eq!(notices(), [notice]);
    for text in ["three", "four"] {
        assert_eq!(say(text)["turn"]["reply"], "Here.");
    }
    let resumed: Vec<Option<String>> = here.sent().into_iter().map(|(_, s)| s).collect();
    let known = Some("s-here".to_string());
    assert_eq!(resumed, [None, known.clone(), known]);
    assert_eq!(notices(), [notice], "once per chat");
    let bot = Value::from_iter([("bot", "assistant")]);
    ops.call(&app(), ops::BOTS_CHAT_NEW, &bot)
        .expect("new chat");
    assert_eq!(say("five")["turn"]["reply"], "Hi.");
    assert_eq!(say("six")["turn"]["reply"], "Here.");
    assert_eq!(notices(), [notice, notice], "again in the next chat");
}

#[cfg(unix)]
#[test]
fn a_chat_on_a_member_machine_and_its_rebuild_here_get_the_owners_notes() {
    use crate::bots_reach::marks_tests::{answer, OldMachine};
    let d = dir();
    let (spawn, _) = held();
    let ops = installed(&d.0, spawn);
    let old = OldMachine::new(answer());
    ops.bind_reach(Arc::new(OldReach(old.clone(), d.0.clone())));
    let here = Arc::new(FakeSpawner::new(vec![answer(); 2]));
    ops.bind_spawner(here.clone());
    ops.bind_notify(Arc::new(|_| {}));
    pin(&ops);
    let note = json!({"bot": "assistant", "text": "Drinks green tea", "core": "user"});
    ops.call(&app(), ops::BOTS_MEMORY_APPLY, &note)
        .expect("a note");
    for text in ["one", "two"] {
        let ops = ops.clone();
        let args = json!({"bot": "assistant", "text": text, "wait": true});
        within(20, move || ops.call(&app(), ops::BOTS_SAY, &args)).expect("say");
    }
    let far = old.starts.lock().expect("starts")[0]["prompt"].to_string();
    assert!(far.contains("Drinks green tea"), "{far}");
    let rebuilt = here.sent().remove(0).0;
    assert!(rebuilt.contains("Drinks green tea"), "{rebuilt}");
}
