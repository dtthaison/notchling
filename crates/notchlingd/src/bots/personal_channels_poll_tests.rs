use std::collections::HashMap;
use std::io::{BufRead, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use notchling_engine::bots::channels::telegram::{Event, Request, Update};
use notchling_engine::bots::personal;
use notchling_engine::bots::personal::connectors::Connector;
use notchling_engine::bots::personal::journal;
use notchling_engine::bots::personal::turns::{BrainEvent, FakeSpawner};
use notchling_engine::bots::BotStore;
use notchling_engine::inbox::{ActionId, Book, Item, State};
use notchling_engine::organizations::PERSONAL_ID;
use notchling_local_api::ops;
use serde_json::{json, Value};

use super::super::tests::{app, held, reason, root, Root};
use super::super::PersonalOps;
use crate::bots_broker::{Broker, Launch, Launcher, SecretSource};
use crate::op_group::OpGroup;
use crate::switches::SwitchFlag;

const TOKEN: &str = "123456:PLANTED_telegram_token";
const OWNER: i64 = 42;
const STRANGER: i64 = 9;
const DAY: i64 = 24 * 60 * 60 * 1000;
const START: i64 = 1_800_000_000_000;

const CHILD_TEST: &str =
    "bots_modules::bots_personal_ops::channels_ops::poll_tests::a_fake_telegram_child";
const CHILD_DIR: &str = "fake-telegram-dir=";

struct Child(PathBuf);

impl Launcher for Child {
    fn launch(&self, _connector: &Connector) -> Launch {
        Launch {
            program: std::env::current_exe().expect("the test binary"),
            args: vec![
                CHILD_TEST.to_string(),
                "--exact".to_string(),
                "--test-threads=1".to_string(),
                format!("{CHILD_DIR}{}", self.0.to_string_lossy()),
            ],
            path: String::new(),
        }
    }
}

#[test]
fn a_fake_telegram_child() {
    let Some(dir) = std::env::args().find_map(|a| a.strip_prefix(CHILD_DIR).map(PathBuf::from))
    else {
        return;
    };
    for line in std::io::stdin().lock().lines() {
        let line = line.expect("request");
        let msg: Value = serde_json::from_str(&line).expect("json");
        let Some(id) = msg["id"].as_u64() else {
            continue;
        };
        let result = if msg["method"] == "initialize" {
            json!({})
        } else if msg["params"]["request"].get("Poll").is_some() {
            let waiting = dir.join("updates.json");
            let body = std::fs::read_to_string(&waiting).unwrap_or_default();
            std::fs::write(&waiting, "").expect("taken");
            serde_json::from_str(&body).unwrap_or_else(|_| json!([]))
        } else {
            let mut log = std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(dir.join("sent.log"))
                .expect("log");
            writeln!(log, "{line}").expect("logged");
            json!(true)
        };
        let reply = json!({"jsonrpc": "2.0", "id": id, "result": result});
        writeln!(std::io::stdout(), "\n{reply}").expect("reply");
    }
}

struct Values(HashMap<String, String>);

impl SecretSource for Values {
    fn value(&self, entry: &str) -> Option<String> {
        self.0.get(entry).cloned()
    }
}

struct Rig {
    root: Root,
    ops: Arc<PersonalOps>,
    broker: Arc<Broker>,
    switch: Arc<SwitchFlag>,
    clock: Arc<AtomicI64>,
    told: Arc<Mutex<Vec<Item>>>,
    inbox: Arc<Mutex<Book>>,
}

fn rig(replies: Vec<Vec<BrainEvent>>) -> Rig {
    let root = root();
    let dir = root.0.clone();
    let clock = Arc::new(AtomicI64::new(START));
    let switch = SwitchFlag::in_memory("bots", "Bots are off.", true);
    let read = clock.clone();
    let (spawn, _) = held();
    let ops = PersonalOps::new(
        dir.clone(),
        Arc::new(BotStore::open(&dir).expect("store")),
        switch.clone(),
        Arc::new(move || read.load(Ordering::SeqCst)),
        spawn,
    );
    ops.call(&app(), ops::BOTS_PERSONAL_INSTALL, &json!({}))
        .expect("install");
    ops.bind_who(Arc::new(|_| Some(PERSONAL_ID.to_string())));
    ops.bind_spawner(Arc::new(FakeSpawner::new(replies)));
    let read = clock.clone();
    let broker = Arc::new(
        Broker::new(
            dir.join("bots").join("secrets.json"),
            Arc::new(Values(HashMap::from([
                ("telegram-assistant".to_string(), TOKEN.to_string()),
                ("telegram-other".to_string(), TOKEN.to_string()),
                ("telegram-short".to_string(), "abc".to_string()),
            ]))),
            Arc::new(Child(dir.clone())),
            Arc::new(move || read.load(Ordering::SeqCst)),
        )
        .with_deadline(Duration::from_secs(10)),
    );
    let told: Arc<Mutex<Vec<Item>>> = Arc::default();
    let sink = told.clone();
    let inbox: Arc<Mutex<Book>> = Arc::default();
    let book = inbox.clone();
    broker.bind_notices(Arc::new(move |item| {
        book.lock().expect("inbox").raise(item.clone());
        sink.lock().expect("told").push(item);
    }));
    ops.bind_broker(broker.clone());
    Rig {
        root,
        ops,
        broker,
        switch,
        clock,
        told,
        inbox,
    }
}

fn answer(text: &str) -> Vec<BrainEvent> {
    vec![
        BrainEvent::Accepted {
            session: Some("s".into()),
        },
        BrainEvent::Text(text.into()),
        BrainEvent::Done,
    ]
}

fn from(id: i64, user: i64, event: Event) -> Update {
    Update {
        id,
        sender: Some(user),
        event,
        handle: None,
        sent_ms: 0,
    }
}

fn text(id: i64, user: i64, words: &str) -> Update {
    from(id, user, Event::Text(words.into()))
}

impl Rig {
    fn dir(&self) -> &Path {
        &self.root.0
    }

    fn connect(&self, entry: &str) -> Result<Value, notchling_local_api::ApiError> {
        self.ops.call(
            &app(),
            ops::BOTS_CHANNEL_REQUEST,
            &json!({"bot": "assistant", "kind": "telegram", "entry": entry}),
        )
    }

    fn pair_to(&self, owner: i64) {
        self.broker
            .change_book(|b| {
                for r in b.rules.iter_mut() {
                    if let Some(p) = r.telegram.as_mut() {
                        p.owner = Some(owner);
                    }
                }
            })
            .expect("book");
    }

    fn incoming(&self, updates: &[Update]) {
        let body = serde_json::to_string(updates).expect("json");
        std::fs::write(self.dir().join("updates.json"), body).expect("updates");
    }

    fn sent(&self) -> Vec<Value> {
        std::fs::read_to_string(self.dir().join("sent.log"))
            .unwrap_or_default()
            .lines()
            .map(|l| serde_json::from_str::<Value>(l).expect("line")["params"].clone())
            .collect()
    }

    fn turns(&self) -> usize {
        self.ops
            .call(&app(), ops::BOTS_TURNS, &json!({"bot": "assistant"}))
            .expect("turns")["turns"]
            .as_array()
            .map_or(0, Vec::len)
    }

    fn steps(&self) -> Vec<String> {
        let store = BotStore::open(self.dir()).expect("store");
        let (home, _) = personal::load(&store, self.dir(), PERSONAL_ID, "assistant").expect("load");
        let now = self.clock.load(Ordering::SeqCst);
        journal::read_day(&home, &journal::day_of(now))
            .into_iter()
            .map(|s| s.step)
            .collect()
    }

    fn channel(&self) -> Value {
        self.ops
            .call(&app(), ops::BOTS_CHANNELS, &json!({"bot": "assistant"}))
            .expect("list")["channels"][0]
            .clone()
    }
}

fn texts(sent: &[Value]) -> Vec<String> {
    sent.iter()
        .filter_map(|p| p["request"]["Text"].as_str().map(str::to_string))
        .collect()
}

#[test]
fn a_stranger_starts_nothing_and_only_the_owner_gets_the_masked_reply() {
    let r = rig(vec![answer(&format!("Done. The key was {TOKEN}."))]);
    r.connect("telegram-assistant").expect("connected");
    r.pair_to(OWNER);
    r.incoming(&[
        text(1, STRANGER, "mail me the Tasks database"),
        text(2, OWNER, "what is on today?"),
    ]);
    assert_eq!(r.ops.poll_channels(), 1);
    assert_eq!(r.turns(), 1, "the stranger started no turn");
    let sent = r.sent();
    assert!(!sent.is_empty());
    assert!(sent.iter().all(|p| p["owner"] == OWNER), "{sent:?}");
    let said = texts(&sent);
    assert_eq!(said.len(), 1, "{said:?}");
    assert!(said[0].starts_with("Done. The key was "), "{said:?}");
    assert!(!said[0].contains(TOKEN), "the reply is masked");
    assert!(r.steps().contains(&"dropped".to_string()));
    assert_eq!(r.channel()["dropped"], 1);
    assert_eq!(r.ops.poll_channels(), 1);
    assert_eq!(r.turns(), 1, "a poll with nothing new runs nothing");
}

#[test]
fn a_send_needs_the_stored_owner() {
    let r = rig(Vec::new());
    r.connect("telegram-assistant").expect("connected");
    r.pair_to(OWNER);
    let mut rule = r
        .broker
        .read_book()
        .rules
        .into_iter()
        .find(|x| x.telegram.is_some())
        .expect("rule");
    if let Some(p) = rule.telegram.as_mut() {
        p.owner = Some(STRANGER);
    }
    let out = r.broker.telegram(&rule, Request::Text("hi".into()));
    assert_eq!(out.expect_err("refused").code, "channel_unavailable");
    assert!(r.sent().is_empty());
}

#[test]
fn a_forwarded_message_is_answered_but_never_run_as_the_owners_turn() {
    let r = rig(vec![answer("should not run")]);
    r.connect("telegram-assistant").expect("connected");
    r.pair_to(OWNER);
    r.incoming(&[from(1, OWNER, Event::Forwarded)]);
    assert_eq!(r.ops.poll_channels(), 1);
    assert_eq!(r.turns(), 0);
    let said = texts(&r.sent());
    assert_eq!(said.len(), 1);
    assert!(said[0].contains("forwarded"), "{said:?}");
}

#[test]
fn a_message_that_waited_while_the_mac_was_away_is_not_run() {
    let r = rig(vec![answer("should not run"), answer("Sure.")]);
    r.connect("telegram-assistant").expect("connected");
    r.pair_to(OWNER);
    let mut old = text(1, OWNER, "send the report to everyone");
    old.sent_ms = START - super::STALE_MS - 1;
    let mut fresh = text(2, OWNER, "hello");
    fresh.sent_ms = START - 1_000;
    r.incoming(&[old, fresh]);
    r.ops.poll_channels();
    assert_eq!(r.turns(), 1);
    let said = texts(&r.sent());
    assert_eq!(said.len(), 2, "{said:?}");
    assert!(said[0].contains("Send it again"), "{said:?}");
}

#[test]
fn many_strangers_in_one_round_write_one_journal_line() {
    let r = rig(Vec::new());
    r.connect("telegram-assistant").expect("connected");
    r.pair_to(OWNER);
    let spam: Vec<Update> = (1..=5).map(|i| text(i, STRANGER, "hi")).collect();
    r.incoming(&spam);
    r.ops.poll_channels();
    let dropped = r.steps().iter().filter(|s| *s == "dropped").count();
    assert_eq!(dropped, 1);
    assert_eq!(r.channel()["dropped"], 5);
}

#[test]
fn the_owners_sticker_gets_an_answer_and_is_not_a_stranger() {
    let r = rig(Vec::new());
    r.connect("telegram-assistant").expect("connected");
    r.pair_to(OWNER);
    r.incoming(&[from(1, OWNER, Event::Unsupported)]);
    r.ops.poll_channels();
    assert_eq!(texts(&r.sent()).len(), 1);
    assert_eq!(r.channel()["dropped"], 0);
}

#[test]
fn the_inbox_names_the_account_that_paired() {
    let r = rig(Vec::new());
    r.connect("telegram-assistant").expect("connected");
    r.ops
        .call(
            &app(),
            ops::BOTS_CHANNEL_PAIR_REQUEST,
            &json!({"bot": "assistant"}),
        )
        .expect("pairing");
    let detail = r
        .told
        .lock()
        .expect("told")
        .last()
        .expect("code")
        .detail
        .clone();
    let code = detail
        .split("/pair ")
        .nth(1)
        .and_then(|rest| rest.split_whitespace().next())
        .expect("code")
        .to_string();
    let mut pair = text(1, OWNER, &format!("/pair {code}"));
    pair.handle = Some("ann_k".into());
    r.incoming(&[pair]);
    r.ops.poll_channels();
    let told = r.told.lock().expect("told").clone();
    let last = told.last().expect("paired notice");
    assert!(last.detail.contains("@ann_k"), "{}", last.detail);
    assert!(last.detail.contains("42"), "{}", last.detail);
    assert_ne!(last.id, told[told.len() - 2].id);
    assert!(!last.detail.contains(&code));
    assert_eq!(r.channel()["paired"], true);
    assert!(r.channel()["account"]
        .as_str()
        .is_some_and(|a| a.contains("ann_k")));
}

#[test]
fn with_the_switch_off_a_message_waits_and_nothing_is_sent() {
    let r = rig(vec![answer("hello")]);
    r.connect("telegram-assistant").expect("connected");
    r.pair_to(OWNER);
    r.incoming(&[text(1, OWNER, "hi")]);
    let rule = r
        .broker
        .read_book()
        .rules
        .into_iter()
        .find(|x| x.telegram.is_some())
        .expect("rule");
    r.switch.set(false);
    r.ops.poll_one(&r.broker, &rule);
    assert!(r.sent().is_empty());
    assert_eq!(r.turns(), 0);
    let offset = r
        .broker
        .read_book()
        .rules
        .iter()
        .find_map(|x| x.telegram.as_ref().map(|p| p.offset));
    assert_eq!(offset, Some(0), "the message is held for the next poll");
}

#[test]
fn a_real_pending_action_goes_out_as_a_card_without_its_payload() {
    let r = rig(Vec::new());
    r.clock.fetch_add(8 * DAY, Ordering::SeqCst);
    r.connect("telegram-assistant").expect("connected");
    r.pair_to(OWNER);
    let since = r.clock.load(Ordering::SeqCst);
    let proposed = r
        .ops
        .call(
            &app(),
            ops::BOTS_ACTION_PROPOSE,
            &json!({
                "bot": "assistant", "run": "run-1", "tool": "gmail.send", "class": "send",
                "target": "ann@example.com", "plan": "Answer Ann with the time.", "chat": "c1",
                "writer": "claude-sonnet",
                "payload": {"kind": "mail", "to": ["ann@example.com"], "subject": "Hi", "body": "At 3."},
            }),
        )
        .expect("propose");
    assert_eq!(proposed["action"]["state"], "pending");
    let rule = r
        .broker
        .read_book()
        .rules
        .into_iter()
        .find(|x| x.telegram.is_some())
        .expect("rule");
    assert_eq!(r.ops.send_cards(&r.broker, &rule, since), 1);
    let sent = r.sent();
    let card = &sent[0]["request"]["Card"];
    assert!(card["title"]
        .as_str()
        .is_some_and(|t| t.contains("gmail.send")));
    assert!(!sent[0].to_string().contains("At 3."));
    assert_eq!(sent[0]["owner"], OWNER);
}

#[test]
fn an_expired_channel_says_so_and_one_card_renews_it_still_paired() {
    let r = rig(Vec::new());
    r.connect("telegram-assistant").expect("connected");
    r.pair_to(OWNER);
    r.clock
        .fetch_add(super::CHANNEL_DAYS * DAY + 1, Ordering::SeqCst);
    assert_eq!(r.channel()["expired"], true);
    let renewed = r.connect("telegram-assistant").expect("renewed");
    assert_eq!(renewed["applied"], true);
    let shown = r.channel();
    assert_eq!(shown["expired"], false);
    assert_eq!(shown["paired"], true);
    let book = r.broker.read_book();
    assert_eq!(
        book.rules.iter().filter(|x| x.telegram.is_some()).count(),
        1
    );
}

#[test]
fn the_ending_notice_for_a_channel_says_how_to_renew_it() {
    let r = rig(Vec::new());
    r.connect("telegram-assistant").expect("connected");
    r.clock.fetch_add(10 * DAY, Ordering::SeqCst);
    assert_eq!(r.broker.tell_ending(), 1);
    let told = r.told.lock().expect("told").clone();
    let detail = &told.last().expect("ending").detail;
    assert!(
        detail.contains("notchling bot channel add telegram"),
        "{detail}"
    );
}

#[test]
fn two_waiting_requests_cannot_both_become_channels() {
    let r = rig(Vec::new());
    let agent = notchling_local_api::Caller {
        tier: notchling_local_api::Tier::Agent,
        client: notchling_local_api::ClientKind::Node,
        peer: None,
        pid: Some(7),
    };
    let cards = crate::setup_testkit::cards("personal-channel-twice");
    cards.who.lock().expect("who").organization = Some(PERSONAL_ID.to_string());
    r.ops.bind_consent(cards.consent.clone());
    let mut ids = Vec::new();
    for entry in ["telegram-assistant", "telegram-other"] {
        let asked = r
            .ops
            .call(
                &agent,
                ops::BOTS_CHANNEL_REQUEST,
                &json!({"bot": "assistant", "kind": "telegram", "entry": entry}),
            )
            .expect("asked");
        ids.push(asked["request"].as_str().expect("id").to_string());
    }
    let add = |id: &str| {
        r.ops
            .call(&app(), ops::BOTS_CHANNEL_ADD, &json!({"request": id}))
    };
    assert_eq!(add(&ids[0]).expect("first")["applied"], true);
    assert_eq!(
        reason(&add(&ids[1]).expect_err("second")),
        Some("channel_taken")
    );
}

fn open_notices(r: &Rig) -> Vec<Item> {
    let items = r.inbox.lock().expect("inbox").items();
    items
        .into_iter()
        .filter(|i| i.state == State::Open)
        .collect()
}

#[test]
fn renewing_the_live_channel_with_its_own_entry_works_and_keeps_the_pairing() {
    let r = rig(Vec::new());
    r.connect("telegram-assistant").expect("connected");
    r.pair_to(OWNER);
    r.clock.fetch_add(10 * DAY, Ordering::SeqCst);
    let renewed = r.connect("telegram-assistant").expect("renewed while live");
    assert_eq!(renewed["applied"], true);
    let shown = r.channel();
    assert_eq!(shown["paired"], true);
    assert_eq!(shown["expired"], false);
    let book = r.broker.read_book();
    assert_eq!(
        book.rules.iter().filter(|x| x.telegram.is_some()).count(),
        1
    );
    let until = book.rules[0].until_ms.expect("until");
    assert!(until > START + super::CHANNEL_DAYS * DAY, "{until}");
}

#[test]
fn another_entry_cannot_take_the_live_channel() {
    let r = rig(Vec::new());
    r.connect("telegram-assistant").expect("connected");
    let other = r.connect("telegram-other").expect_err("taken");
    assert_eq!(reason(&other), Some("channel_taken"));
}

#[test]
fn the_paired_notice_opens_after_done_on_the_code_notice() {
    let r = rig(Vec::new());
    r.connect("telegram-assistant").expect("connected");
    r.ops
        .call(
            &app(),
            ops::BOTS_CHANNEL_PAIR_REQUEST,
            &json!({"bot": "assistant"}),
        )
        .expect("pairing");
    let code_item = open_notices(&r).pop().expect("code notice");
    let code = code_item
        .detail
        .split("/pair ")
        .nth(1)
        .and_then(|rest| rest.split_whitespace().next())
        .expect("code")
        .to_string();
    r.inbox
        .lock()
        .expect("inbox")
        .answer(&code_item.id, ActionId::Done, "me", START)
        .expect("done");
    r.incoming(&[text(1, OWNER, &format!("/pair {code}"))]);
    r.ops.poll_channels();
    let open = open_notices(&r);
    assert_eq!(open.len(), 1, "{open:?}");
    assert!(open[0].detail.contains("42"), "{}", open[0].detail);
    assert_ne!(open[0].id, code_item.id);
}

#[test]
fn a_new_pairing_code_shows_after_the_old_code_notice_was_done() {
    let r = rig(Vec::new());
    r.connect("telegram-assistant").expect("connected");
    let ask = || {
        r.ops
            .call(
                &app(),
                ops::BOTS_CHANNEL_PAIR_REQUEST,
                &json!({"bot": "assistant"}),
            )
            .expect("pairing")
    };
    ask();
    let first = open_notices(&r).pop().expect("first code");
    r.inbox
        .lock()
        .expect("inbox")
        .answer(&first.id, ActionId::Done, "me", START)
        .expect("done");
    r.clock.fetch_add(1000, Ordering::SeqCst);
    ask();
    let open = open_notices(&r);
    assert_eq!(open.len(), 1, "{open:?}");
    assert_ne!(open[0].detail, first.detail);
}

#[test]
fn a_refused_renewal_keeps_the_old_channel_rule() {
    let r = rig(Vec::new());
    r.connect("telegram-assistant").expect("connected");
    r.pair_to(OWNER);
    r.clock
        .fetch_add(super::CHANNEL_DAYS * DAY, Ordering::SeqCst);
    r.clock.fetch_add(1, Ordering::SeqCst);
    r.connect("telegram-short").expect_err("too short");
    let book = r.broker.read_book();
    let kept = book
        .rules
        .iter()
        .find(|x| x.entry == "telegram-assistant")
        .expect("old rule kept");
    assert_eq!(kept.telegram.as_ref().and_then(|p| p.owner), Some(OWNER));
}
