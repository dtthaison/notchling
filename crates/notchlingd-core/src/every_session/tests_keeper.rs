use super::*;
use notchling_local_api::topics;
use std::sync::atomic::{AtomicBool, AtomicI64};
use std::sync::mpsc::{Receiver, Sender};
use std::time::Instant;

const QUIET: Duration = Duration::from_millis(1_300);

#[derive(Debug)]
struct Sent {
    topic: String,
    event: String,
    data: Value,
}

struct Events(Mutex<Sender<Sent>>, Arc<AtomicBool>);

impl Events {
    fn new(sender: Sender<Sent>) -> Arc<Events> {
        Arc::new(Events(Mutex::new(sender), Arc::new(AtomicBool::new(true))))
    }
}

impl Room for Events {
    fn publish(&self, topic: &str, event: &str, data: &Value) {
        let _ = lock(&self.0).send(Sent {
            topic: topic.to_owned(),
            event: event.to_owned(),
            data: data.clone(),
        });
    }

    fn can_answer(&self) -> bool {
        false
    }

    fn can_follow(&self, _topic: &str) -> bool {
        false
    }

    fn followed(&self, topic: &str) -> bool {
        topic == topics::SESSIONS_OTHERS && self.1.load(Ordering::SeqCst)
    }
}

#[derive(Default)]
struct FakeWatch {
    opened: Mutex<Vec<Vec<PathBuf>>>,
    sender: Mutex<Option<Sender<Batch>>>,
    refuses: bool,
}

impl FakeWatch {
    fn watch(self: &Arc<FakeWatch>) -> Watch {
        let fake = self.clone();
        Box::new(move |folders| {
            let (sender, batches) = mpsc::channel();
            lock(&fake.opened).push(folders);
            if fake.refuses {
                return None;
            }
            *lock(&fake.sender) = Some(sender);
            Some((Box::new(()) as Box<dyn Send>, batches))
        })
    }

    fn opened(&self) -> usize {
        lock(&self.opened).len()
    }

    fn send(&self, batch: Batch) -> bool {
        lock(&self.sender)
            .as_ref()
            .is_some_and(|sender| sender.send(batch).is_ok())
    }
}

struct Running {
    rig: Rig,
    watch: Arc<FakeWatch>,
    events: Receiver<Sent>,
    now: Arc<AtomicI64>,
    followed: Arc<AtomicBool>,
}

fn clock(now: &Arc<AtomicI64>) -> Clock {
    let now = now.clone();
    Arc::new(move || now.load(Ordering::SeqCst))
}

fn until(what: &str, ready: impl Fn() -> bool) {
    let deadline = Instant::now() + WAIT;
    while !ready() {
        assert!(Instant::now() < deadline, "{what}");
        std::thread::sleep(Duration::from_millis(10));
    }
}

impl Running {
    fn start(rig: Rig, watch: FakeWatch) -> Running {
        let watch = Arc::new(watch);
        let (sender, events) = mpsc::channel();
        let now = Arc::new(AtomicI64::new(AT));
        let room = Events::new(sender);
        let followed = room.1.clone();
        rig.every.keep_watching(room, clock(&now), watch.watch());
        until("the first read", || {
            rig.first.reads() >= 1 && rig.second.reads() >= 1
        });
        Running {
            rig,
            watch,
            events,
            now,
            followed,
        }
    }

    fn pass(&self, ms: i64) {
        self.now.fetch_add(ms, Ordering::SeqCst);
    }

    fn next(&self) -> Vec<String> {
        let sent = self.events.recv_timeout(WAIT).expect("an event");
        assert_eq!(sent.topic, topics::SESSIONS_OTHERS);
        assert_eq!(sent.event, topics::SESSIONS_OTHERS);
        sent.data["rows"]
            .as_array()
            .unwrap()
            .iter()
            .map(|row| row["id"].as_str().unwrap().to_owned())
            .collect()
    }

    fn both(&self) -> (Vec<Value>, Vec<Value>) {
        let sent = self.events.recv_timeout(WAIT).expect("an event");
        let list = |key: &str| sent.data[key].as_array().cloned().unwrap_or_default();
        (list("rows"), list("delegated"))
    }

    fn quiet(&self) {
        if let Ok(sent) = self.events.recv_timeout(QUIET) {
            panic!("an event nobody needed: {sent:?}");
        }
    }
}

#[test]
fn an_event_is_sent_once_for_each_change() {
    let kept = Running::start(Rig::new(), FakeWatch::default());
    assert_eq!(kept.next(), ["agy:a", "agy:b"]);
    kept.pass(CACHE_MS);
    assert!(kept.watch.send(kept.rig.batch("one/file")));
    until("the write is read", || kept.rig.first.reads() == 2);
    kept.quiet();
    kept.rig.first.give(vec![done("agy:a"), done("agy:c")]);
    kept.pass(CACHE_MS);
    assert!(kept.watch.send(kept.rig.batch("one/file")));
    assert_eq!(kept.next(), ["agy:a", "agy:c", "agy:b"]);
    kept.quiet();
    let now = kept.now.load(Ordering::SeqCst);
    assert_eq!(kept.rig.ids(now), ["agy:a", "agy:c", "agy:b"]);
}

#[test]
fn a_session_that_moves_to_another_store_is_never_missing() {
    let kept = Running::start(Rig::new(), FakeWatch::default());
    kept.next();
    kept.rig.first.give(Vec::new());
    kept.rig.second.give(vec![done("agy:b"), done("agy:a")]);
    kept.pass(SAFETY_MS);
    until("both stores", || kept.rig.reads() == (2, 2));
    kept.quiet();
    kept.rig.first.give(vec![done("agy:a")]);
    let mut moved = done("agy:a");
    moved.name = "Renamed".to_owned();
    kept.rig.second.give(vec![done("agy:b"), moved]);
    kept.pass(SAFETY_MS);
    until("both stores again", || kept.rig.reads() == (3, 3));
    kept.quiet();
}

#[test]
fn what_an_asker_read_is_still_sent() {
    let kept = Running::start(Rig::new(), FakeWatch::default());
    kept.next();
    kept.rig.first.give(Vec::new());
    kept.rig.every.agents_now(CODEX, AT + CACHE_MS);
    assert_eq!(kept.next(), ["agy:b"]);
}

#[test]
fn nothing_is_read_while_nobody_follows_and_an_asker_still_gets_the_newest() {
    let kept = Running::start(Rig::new(), FakeWatch::default());
    kept.next();
    kept.followed.store(false, Ordering::SeqCst);
    let reads = kept.rig.reads();
    kept.rig.first.give(vec![done("agy:a"), done("agy:c")]);
    kept.pass(2 * SAFETY_MS);
    assert!(kept.watch.send(kept.rig.batch("one/file")));
    kept.quiet();
    assert_eq!(kept.rig.reads(), reads);
    let now = kept.now.load(Ordering::SeqCst);
    assert_eq!(kept.rig.ids(now), ["agy:a", "agy:c", "agy:b"]);
    kept.quiet();
    kept.followed.store(true, Ordering::SeqCst);
    kept.quiet();
    kept.rig.first.give(Vec::new());
    kept.pass(SAFETY_MS);
    assert_eq!(kept.next(), ["agy:b"]);
}

#[test]
fn an_empty_list_is_not_sent_until_a_row_was() {
    let rig = Rig::new();
    rig.first.give(Vec::new());
    rig.second.give(Vec::new());
    let kept = Running::start(rig, FakeWatch::default());
    kept.quiet();
    kept.rig.first.give(vec![done("agy:a")]);
    kept.pass(SAFETY_MS);
    assert_eq!(kept.next(), ["agy:a"]);
    kept.rig.first.give(Vec::new());
    kept.pass(SAFETY_MS);
    assert!(kept.next().is_empty());
}

#[test]
fn closing_ends_the_keeper_and_asking_reads_as_before() {
    let kept = Running::start(Rig::new(), FakeWatch::default());
    let began = Instant::now();
    kept.rig.every.close();
    assert!(began.elapsed() < Duration::from_secs(4));
    assert!(
        !kept.watch.send(kept.rig.batch("one/file")),
        "the watch is still open"
    );
    let reads = kept.rig.reads();
    kept.rig.every.agents(AT + CACHE_MS);
    assert_eq!(kept.rig.reads(), (reads.0 + 1, reads.1 + 1));
}

#[test]
fn dropping_the_list_ends_the_keeper() {
    let Running { rig, watch, .. } = Running::start(Rig::new(), FakeWatch::default());
    let batch = rig.batch("one/file");
    drop(rig);
    assert!(!watch.send(batch));
}

#[test]
fn a_folder_that_appears_is_read_and_watched_within_two_seconds() {
    let kept = Running::start(Rig::new(), FakeWatch::default());
    let two = kept.rig.dir.path().join("two");
    assert!(!lock(&kept.watch.opened)[0].contains(&two));
    kept.pass(SAFETY_MS);
    until("the safety read", || kept.rig.reads() == (2, 2));
    assert_eq!(kept.watch.opened(), 1, "nothing changed");
    std::fs::create_dir_all(&two).unwrap();
    kept.pass(CACHE_MS);
    until("the new folder", || kept.watch.opened() == 2);
    assert!(lock(&kept.watch.opened)[1].contains(&two));
    until("its rows", || kept.rig.second.reads() == 3);
}

#[cfg(unix)]
#[test]
fn a_folder_that_is_replaced_is_read_and_watched_within_two_seconds() {
    let kept = Running::start(Rig::new(), FakeWatch::default());
    let one = kept.rig.dir.path().join("one");
    assert!(lock(&kept.watch.opened)[0].contains(&one));
    std::fs::rename(&one, kept.rig.dir.path().join("old")).unwrap();
    std::fs::create_dir_all(&one).unwrap();
    kept.pass(CACHE_MS);
    until("the other folder", || kept.watch.opened() == 2);
    until("its rows", || kept.rig.first.reads() == 2);
}

fn polled(kept: &Running) {
    let reads = kept.rig.reads();
    kept.pass(UNWATCHED_MS - 1);
    std::thread::sleep(QUIET);
    assert_eq!(kept.rig.reads(), reads);
    kept.pass(1);
    until("read every five seconds", || {
        kept.rig.reads() == (reads.0 + 1, reads.1 + 1)
    });
}

#[test]
fn a_watch_that_cannot_start_reads_every_five_seconds() {
    let kept = Running::start(
        Rig::new(),
        FakeWatch {
            refuses: true,
            ..FakeWatch::default()
        },
    );
    polled(&kept);
    assert_eq!(kept.rig.every.kept.caller_rule(), Rule::OnDemand);
}

#[test]
fn a_watch_that_dies_is_replaced_at_the_safety_check() {
    let kept = Running::start(Rig::new(), FakeWatch::default());
    *lock(&kept.watch.sender) = None;
    until("the loss is seen", || {
        kept.rig.every.kept.caller_rule() == Rule::OnDemand
    });
    polled(&kept);
    kept.pass(SAFETY_MS);
    until("a new watch", || kept.watch.opened() == 2);
}

#[test]
fn the_system_watcher_sees_a_write_under_a_tool_folder() {
    let rig = Rig::new();
    let (sender, events) = mpsc::channel();
    rig.every
        .keep(Events::new(sender), Arc::new(crate::acting_ops::now_ms));
    events.recv_timeout(WAIT).expect("the first list");
    let by_events = rig.every.kept.caller_rule() == Rule::Events;
    assert_eq!(by_events, cfg!(target_os = "macos"));
    rig.first.give(vec![done("agy:written")]);
    let deadline = Instant::now() + WAIT;
    let mut turn = 0;
    loop {
        turn += 1;
        std::fs::write(rig.dir.path().join("one/file"), turn.to_string()).unwrap();
        if let Ok(sent) = events.recv_timeout(Duration::from_millis(500)) {
            assert_eq!(sent.data["rows"][0]["id"], "agy:written");
            break;
        }
        assert!(Instant::now() < deadline, "the write was never seen");
    }
    rig.every.close();
}

fn named(rows: &[Value]) -> Vec<(&str, &str)> {
    rows.iter()
        .map(|row| (row["id"].as_str().unwrap(), row["name"].as_str().unwrap()))
        .collect()
}

#[test]
fn delegated_rows_are_sent_apart_and_a_change_to_one_alone_sends_the_event() {
    let rig = Rig::new();
    lock(&rig.hidden).insert("agy:job".to_owned());
    rig.first.give(vec![done("agy:a"), done("agy:job")]);
    let kept = Running::start(rig, FakeWatch::default());
    let (rows, delegated) = kept.both();
    assert_eq!(named(&rows), [("agy:a", "agy:a"), ("agy:b", "agy:b")]);
    assert_eq!(named(&delegated), [("agy:job", "agy:job")]);
    assert_eq!(delegated[0]["tool"], "antigravity");
    kept.quiet();
    let mut renamed = done("agy:job");
    renamed.name = "Renamed".to_owned();
    kept.rig.first.give(vec![done("agy:a"), renamed]);
    kept.pass(SAFETY_MS);
    let (rows, delegated) = kept.both();
    assert_eq!(named(&rows), [("agy:a", "agy:a"), ("agy:b", "agy:b")]);
    assert_eq!(named(&delegated), [("agy:job", "Renamed")]);
}

#[test]
fn only_the_newest_thirty_delegated_rows_of_a_tool_are_kept() {
    let rig = Rig::new();
    let jobs: Vec<Agent> = (0..40)
        .map(|n| agent(&format!("agy:job-{n:02}"), AgentGroup::Completed, n))
        .collect();
    lock(&rig.hidden).extend(jobs.iter().map(|a| a.id.clone()));
    rig.second.give(jobs);
    rig.first.give(vec![done("agy:a")]);
    let kept = Running::start(rig, FakeWatch::default());
    let (_, delegated) = kept.both();
    let ids: Vec<&str> = delegated.iter().filter_map(|r| r["id"].as_str()).collect();
    let newest: Vec<String> = (10..40).rev().map(|n| format!("agy:job-{n:02}")).collect();
    assert_eq!(ids, newest);
}

#[test]
fn a_run_that_starts_or_ends_is_sent_though_no_file_changed() {
    let rig = Rig::new();
    let runs = runs_of(&rig);
    let kept = Running::start(rig, FakeWatch::default());
    let labels = || -> Vec<String> {
        let rows = kept.both().0;
        rows.iter()
            .map(|row| row["label"].as_str().unwrap_or_default().to_owned())
            .collect()
    };
    assert_eq!(labels(), ["Antigravity", "Antigravity"]);
    lock(&runs).insert("agy:b".to_owned());
    assert_eq!(labels(), ["Antigravity", "Working"]);
    kept.quiet();
    lock(&runs).clear();
    assert_eq!(labels(), ["Antigravity", "Antigravity"]);
    assert_eq!(kept.rig.reads(), (1, 1));
}

#[test]
fn a_working_row_is_sent_again_when_only_who_runs_it_changed() {
    let rig = Rig::new();
    let runs = runs_of(&rig);
    rig.first
        .give(vec![agent("codex:a", AgentGroup::Working, AT)]);
    lock(&runs).insert("codex:a".to_owned());
    let kept = Running::start(rig, FakeWatch::default());
    assert_eq!(kept.both().0[0].get("elsewhere"), None);
    lock(&runs).clear();
    assert_eq!(kept.both().0[0]["elsewhere"], json!(true));
}
