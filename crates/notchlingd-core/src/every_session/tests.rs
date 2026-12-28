use super::kept::{same, ReadRows};
use super::*;
use crate::turn_failures::TurnFailures;
use notchling_engine::removed_sessions::Removals;
use notchling_engine::tools::agy::summaries::Row;
use notchling_platform::watch::Batch;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc;
use tempfile::TempDir;

const WAIT: Duration = Duration::from_secs(15);
const AT: i64 = 1_000_000;

fn agent(id: &str, group: AgentGroup, since_ms: i64) -> Agent {
    let mut agent = agy_agent(&Row {
        id: id.to_owned(),
        title: id.to_owned(),
        folder: "/work/app".to_owned(),
        modified: 0.0,
        running: false,
        steps: None,
    });
    agent.id = id.to_owned();
    agent.group = group;
    agent.since_ms = since_ms;
    agent
}

fn done(id: &str) -> Agent {
    agent(id, AgentGroup::Completed, 1)
}

fn working(id: &str) -> Agent {
    agent(id, AgentGroup::Working, 1)
}

type Hook = Box<dyn Fn() + Send>;

#[derive(Default)]
struct Counted {
    reads: AtomicUsize,
    rows: Mutex<Option<Vec<Agent>>>,
    during: Mutex<Option<Hook>>,
}

impl Counted {
    fn reads(&self) -> usize {
        self.reads.load(Ordering::SeqCst)
    }

    fn give(&self, rows: Vec<Agent>) {
        *lock(&self.rows) = Some(rows);
    }

    fn fail(&self) {
        *lock(&self.rows) = None;
    }

    fn reader(self: &Arc<Counted>) -> ReadRows {
        let counted = self.clone();
        Box::new(move |_, _| {
            if let Some(during) = lock(&counted.during).as_ref() {
                during();
            }
            let rows = lock(&counted.rows).clone();
            counted.reads.fetch_add(1, Ordering::SeqCst);
            rows
        })
    }
}

struct Rig {
    dir: TempDir,
    first: Arc<Counted>,
    second: Arc<Counted>,
    hidden: Arc<Mutex<HashSet<String>>>,
    jobs: Arc<AtomicUsize>,
    every: Arc<EverySession>,
}

impl Rig {
    fn new() -> Rig {
        let dir = tempfile::tempdir().unwrap();
        for folder in ["one", "one-more", "jobs"] {
            std::fs::create_dir_all(dir.path().join(folder)).unwrap();
        }
        let first = Arc::new(Counted::default());
        let second = Arc::new(Counted::default());
        first.give(vec![done("agy:a")]);
        second.give(vec![done("agy:b")]);
        let hidden: Arc<Mutex<HashSet<String>>> = Arc::default();
        let jobs: Arc<AtomicUsize> = Arc::default();
        let (read_hidden, read_jobs) = (hidden.clone(), jobs.clone());
        let every = EverySession::of(
            PathBuf::new(),
            Kept::new(
                Jobs {
                    folder: dir.path().join("jobs"),
                    read: Box::new(move || {
                        read_jobs.fetch_add(1, Ordering::SeqCst);
                        lock(&read_hidden).clone()
                    }),
                },
                vec![
                    Source {
                        tool: CODEX,
                        folders: vec![dir.path().join("one")],
                        read: first.reader(),
                    },
                    Source {
                        tool: ANTIGRAVITY,
                        folders: vec![dir.path().join("two")],
                        read: second.reader(),
                    },
                ],
                SharedFailures::default(),
            ),
        );
        Rig {
            dir,
            first,
            second,
            hidden,
            jobs,
            every: Arc::new(every),
        }
    }

    fn watched() -> Rig {
        let rig = Rig::new();
        rig.every.kept.watched(true);
        rig
    }

    fn batch(&self, file: &str) -> Batch {
        Batch {
            paths: [self.dir.path().join(file)].into(),
            rescan: false,
        }
    }

    fn mark(&self, file: &str) {
        self.every.kept.mark(&self.batch(file));
    }

    fn reads(&self) -> (usize, usize) {
        (self.first.reads(), self.second.reads())
    }

    fn ids(&self, now: i64) -> Vec<String> {
        self.every.agents(now).into_iter().map(|a| a.id).collect()
    }
}

#[test]
fn nothing_is_read_between_two_safety_checks_while_nothing_changes() {
    let rig = Rig::watched();
    for step in 0..300 {
        assert_eq!(rig.ids(AT + step * 99), ["agy:a", "agy:b"]);
        rig.every.values(AT + step * 99);
        rig.every.folders(AT + step * 99);
        rig.every.rows(AT + step * 99);
    }
    assert_eq!(rig.reads(), (1, 1));
    assert_eq!(rig.jobs.load(Ordering::SeqCst), 1);
    rig.every.agents(AT + SAFETY_MS - 1);
    assert_eq!(rig.reads(), (1, 1));
    rig.every.agents(AT + SAFETY_MS);
    assert_eq!(rig.reads(), (2, 2));
}

#[test]
fn a_write_under_one_folder_reads_that_tool_once_and_no_other() {
    let rig = Rig::watched();
    rig.every.agents(AT);
    rig.mark("one/2026/rollout.jsonl");
    rig.every.agents(AT + CACHE_MS - 1);
    assert_eq!(rig.reads(), (1, 1), "no sooner than a cached list was");
    rig.every.agents(AT + CACHE_MS);
    rig.every.agents(AT + CACHE_MS + 1);
    assert_eq!(rig.reads(), (2, 1));
    rig.mark("two/db");
    rig.every.agents(AT + 3 * CACHE_MS);
    assert_eq!(rig.reads(), (2, 2));
    rig.mark("one-more/file");
    rig.mark("elsewhere");
    rig.every.agents(AT + 5 * CACHE_MS);
    assert_eq!(rig.reads(), (2, 2), "a folder beside one is not under it");
    rig.every.kept.mark(&Batch {
        paths: Default::default(),
        rescan: true,
    });
    rig.every.agents(AT + 7 * CACHE_MS);
    assert_eq!(rig.reads(), (3, 3), "lost events mark every tool");
}

#[test]
fn a_change_made_while_a_tool_is_read_is_not_lost() {
    let rig = Rig::watched();
    let kept = Arc::downgrade(&rig.every.kept);
    let batch = rig.batch("one/file");
    *lock(&rig.first.during) = Some(Box::new(move || {
        if let Some(kept) = kept.upgrade() {
            kept.mark(&batch);
        }
    }));
    rig.every.agents(AT);
    *lock(&rig.first.during) = None;
    rig.every.agents(AT + CACHE_MS);
    assert_eq!(rig.reads(), (2, 1));
    rig.every.agents(AT + 2 * CACHE_MS);
    assert_eq!(rig.reads(), (2, 1));
}

#[test]
fn a_row_that_is_working_or_asking_is_read_again_after_five_seconds() {
    for group in [AgentGroup::Working, AgentGroup::NeedsInput] {
        let rig = Rig::watched();
        rig.first.give(vec![agent("agy:a", group, 1)]);
        rig.every.agents(AT);
        rig.first.give(vec![done("agy:a")]);
        assert_eq!(rig.every.agents(AT + LIVE_MS - 1)[0].group, group);
        assert_eq!(
            rig.every.agents(AT + LIVE_MS)[0].group,
            AgentGroup::Completed
        );
        rig.every.agents(AT + 3 * LIVE_MS);
        assert_eq!(rig.reads(), (2, 1), "only the tool with the working row");
    }
}

#[test]
fn without_a_keeper_a_list_is_two_seconds_old_at_most() {
    let rig = Rig::new();
    rig.every.agents(AT);
    rig.every.agents(AT + CACHE_MS - 1);
    assert_eq!(rig.reads(), (1, 1));
    rig.every.agents(AT + CACHE_MS);
    assert_eq!(rig.reads(), (2, 2));
    rig.every.agents(AT - 3_600_000);
    assert_eq!(rig.reads(), (3, 3), "a clock that went back");
}

#[test]
fn a_fresh_read_of_one_tool_is_as_new_as_without_a_keeper() {
    let rig = Rig::watched();
    rig.every.agents(AT);
    rig.first.give(vec![done("agy:a"), done("agy:new")]);
    let rows = rig.every.agents_now(CODEX, AT + CACHE_MS);
    assert_eq!(rows.len(), 2);
    assert_eq!(rig.reads(), (2, 1));
    rig.every.rows_now(AT + 2 * CACHE_MS);
    assert_eq!(rig.reads(), (3, 2));
}

#[test]
fn a_failed_read_keeps_the_last_rows_and_gives_them_up_at_the_safety_check() {
    let rig = Rig::watched();
    rig.every.agents(AT);
    rig.first.fail();
    rig.mark("one/file");
    let failed = AT + CACHE_MS;
    assert_eq!(rig.ids(failed), ["agy:a", "agy:b"]);
    assert_eq!(rig.reads(), (2, 1));
    rig.every.agents(failed + CACHE_MS - 1);
    assert_eq!(rig.reads(), (2, 1), "not tried again at once");
    assert_eq!(rig.ids(failed + CACHE_MS), ["agy:a", "agy:b"]);
    assert_eq!(rig.first.reads(), 3);
    assert_eq!(rig.ids(failed + SAFETY_MS), ["agy:b"]);
    rig.first.give(vec![done("agy:a")]);
    rig.mark("one/file");
    assert_eq!(rig.ids(failed + SAFETY_MS + CACHE_MS), ["agy:a", "agy:b"]);
}

#[test]
fn two_failures_far_apart_are_not_half_a_minute_of_failures() {
    let rig = Rig::watched();
    rig.every.agents(AT);
    rig.first.fail();
    let failed = AT + SAFETY_MS;
    assert_eq!(rig.ids(failed), ["agy:a", "agy:b"]);
    let later = failed + 600_000;
    assert_eq!(rig.ids(later), ["agy:a", "agy:b"], "one more failure");
    assert_eq!(rig.first.reads(), 3);
    assert_eq!(rig.ids(later + SAFETY_MS), ["agy:b"]);
}

#[test]
fn a_tool_that_stays_unreadable_is_tried_every_half_minute_until_something_changes() {
    let rig = Rig::watched();
    rig.first.fail();
    rig.every.agents(AT);
    let given_up = AT + SAFETY_MS;
    rig.every.agents(given_up);
    assert_eq!(rig.first.reads(), 2);
    rig.every.agents(given_up + SAFETY_MS - 1);
    assert_eq!(rig.first.reads(), 2, "nothing changed");
    rig.every.agents(given_up + SAFETY_MS);
    assert_eq!(rig.first.reads(), 3);
    rig.mark("one/file");
    rig.every.agents(given_up + SAFETY_MS + CACHE_MS - 1);
    assert_eq!(rig.first.reads(), 3);
    rig.every.agents(given_up + SAFETY_MS + CACHE_MS);
    assert_eq!(rig.first.reads(), 4, "a change is read as soon as before");
    rig.every
        .agents_now(CODEX, given_up + SAFETY_MS + 2 * CACHE_MS);
    assert_eq!(rig.first.reads(), 5, "somebody who needs it now");
}

#[test]
fn a_row_two_stores_have_is_listed_once() {
    let rig = Rig::watched();
    let mut twin = done("agy:a");
    twin.name = "The other store's".to_owned();
    rig.second.give(vec![twin, done("agy:b")]);
    let rows = rig.every.agents(AT);
    let names: Vec<&str> = rows.iter().map(|a| a.name.as_str()).collect();
    assert_eq!(names, ["agy:a", "agy:b"]);
}

#[test]
fn a_reader_that_panics_is_a_failed_read() {
    let rig = Rig::watched();
    rig.every.agents(AT);
    *lock(&rig.first.during) = Some(Box::new(|| panic!("a broken file")));
    rig.mark("one/file");
    assert_eq!(rig.ids(AT + CACHE_MS), ["agy:a", "agy:b"]);
    *lock(&rig.first.during) = None;
    rig.first.give(vec![done("agy:c")]);
    assert_eq!(rig.ids(AT + 2 * CACHE_MS), ["agy:c", "agy:b"]);
}

#[test]
fn a_first_read_that_fails_is_tried_again() {
    let rig = Rig::watched();
    rig.first.fail();
    assert_eq!(rig.ids(AT), ["agy:b"]);
    rig.first.give(vec![done("agy:a")]);
    assert_eq!(rig.ids(AT + CACHE_MS), ["agy:a", "agy:b"]);
}

#[test]
fn a_job_hides_its_row_at_once_and_its_end_brings_the_row_back() {
    let rig = Rig::watched();
    rig.every.agents(AT);
    lock(&rig.hidden).insert("agy:a".to_owned());
    rig.mark("jobs/one.json");
    assert_eq!(rig.ids(AT + 1), ["agy:b"]);
    assert_eq!(
        rig.reads(),
        (2, 2),
        "the tools read with the new hidden list"
    );
    lock(&rig.hidden).clear();
    rig.mark("jobs/one.json");
    assert_eq!(rig.ids(AT + 2), ["agy:a", "agy:b"]);
    rig.mark("jobs/one.json");
    rig.every.agents(AT + 3);
    assert_eq!(rig.reads(), (3, 3), "the same hidden list reads no tool");
}

#[test]
fn two_askers_share_one_read_and_the_list_is_not_locked_while_it_runs() {
    let rig = Rig::watched();
    let (started, reading) = mpsc::channel();
    let (release, held) = mpsc::channel::<()>();
    let held = Mutex::new(held);
    *lock(&rig.first.during) = Some(Box::new(move || {
        let _ = started.send(());
        let _ = lock(&held).recv_timeout(WAIT);
    }));
    let ask = |every: Arc<EverySession>| {
        let (answer, answered) = mpsc::channel();
        std::thread::spawn(move || answer.send(every.agents(AT).len()));
        answered
    };
    let one = ask(rig.every.clone());
    reading.recv_timeout(WAIT).expect("a read");
    let two = ask(rig.every.clone());
    let (answer, answered) = mpsc::channel();
    let every = rig.every.clone();
    std::thread::spawn(move || answer.send(every.agents_now(ANTIGRAVITY, AT).len()));
    assert_eq!(answered.recv_timeout(WAIT), Ok(1), "another tool is read");
    std::thread::sleep(Duration::from_millis(100));
    release.send(()).unwrap();
    assert_eq!(one.recv_timeout(WAIT), Ok(2));
    assert_eq!(two.recv_timeout(WAIT), Ok(2));
    assert_eq!(rig.reads(), (1, 1));
}

#[test]
fn only_what_the_app_shows_differently_counts_as_a_change() {
    let base = vec![working("agy:a"), done("agy:b")];
    assert!(same(&base, &[done("agy:b"), working("agy:a")]), "order");
    let mut wrote = base.clone();
    wrote[0].since_ms += SINCE_SLACK_MS - 1;
    assert!(same(&base, &wrote));
    wrote[0].since_ms += 1;
    assert!(!same(&base, &wrote));
    let mut touched = base.clone();
    touched[1].since_ms += 1;
    assert!(!same(&base, &touched), "a row that isn't working");
    let mut renamed = base.clone();
    renamed[0].name = "Other".to_owned();
    assert!(!same(&base, &renamed));
    let mut finished = base.clone();
    finished[0].group = AgentGroup::Completed;
    assert!(!same(&base, &finished));
    assert!(!same(&base, &base[..1]));
}

#[path = "tests_keeper.rs"]
mod keeper_thread;

fn runs_of(rig: &Rig) -> Arc<Mutex<HashSet<String>>> {
    let ids: Arc<Mutex<HashSet<String>>> = Arc::default();
    let now = ids.clone();
    rig.every
        .attach_running(Box::new(move || lock(&now).clone()));
    ids
}

#[test]
fn a_row_whose_process_the_daemon_runs_is_working_whatever_its_file_says() {
    let rig = Rig::watched();
    let runs = runs_of(&rig);
    let asking = agent("agy:b", AgentGroup::NeedsInput, 1);
    rig.second.give(vec![asking, done("agy:c")]);
    let row = |id: &str, now: i64| {
        let rows = rig.every.agents(now);
        let row = rows.into_iter().find(|a| a.id == id).expect("a row");
        (row.group, row.label)
    };
    let idle = row("agy:a", AT);
    assert_eq!(idle.0, AgentGroup::Completed);
    let reads = rig.reads();
    lock(&runs).extend(["agy:a".to_owned(), "agy:b".to_owned()]);
    let working = (AgentGroup::Working, "Working".to_owned());
    assert_eq!(row("agy:a", AT + 1), working);
    assert_eq!(row("agy:b", AT + 1).0, AgentGroup::NeedsInput);
    assert_eq!(row("agy:c", AT + 1).0, AgentGroup::Completed);
    let phone = rig.every.rows(AT + 1);
    assert!(phone.iter().any(|r| r.id == "agy:a" && r.working));
    lock(&runs).clear();
    assert_eq!(row("agy:a", AT + 2), idle, "the run ended");
    assert_eq!(rig.reads(), reads, "no file is read for it");
}

fn elsewhere_of(rig: &Rig, now: i64) -> Vec<String> {
    let rows = rig.every.values(now);
    rows.iter()
        .filter(|row| row["elsewhere"] == json!(true))
        .map(|row| row["id"].as_str().unwrap_or_default().to_owned())
        .collect()
}

#[test]
fn a_working_row_the_daemon_cannot_stop_says_it_runs_elsewhere() {
    let rig = Rig::watched();
    let ids = |list: &[&str]| -> Vec<String> { list.iter().map(|id| id.to_string()).collect() };
    let working = |id: &str| agent(id, AgentGroup::Working, 1);
    let asking = agent("agy:asks", AgentGroup::NeedsInput, 1);
    let rows = ["codex:here", "codex:left", "codex:terminal"];
    rig.first.give(rows.iter().map(|id| working(id)).collect());
    rig.second.give(vec![done("agy:b"), asking]);
    assert_eq!(elsewhere_of(&rig, AT), ids(&[]), "nobody told us what runs");
    let runs = runs_of(&rig);
    lock(&runs).insert("codex:here".to_owned());
    let left = Arc::new(LeftTurns::default());
    left.set(["codex:left".to_owned()].into(), Default::default());
    rig.every.attach_left(left.clone());
    assert_eq!(elsewhere_of(&rig, AT + 1), ids(&["codex:terminal"]));
    left.set(Default::default(), Default::default());
    lock(&runs).insert("codex:terminal".to_owned());
    assert_eq!(elsewhere_of(&rig, AT + 2), ids(&["codex:left"]));
}

#[test]
fn a_turn_that_just_ended_is_read_again_and_never_called_elsewhere() {
    let rig = Rig::watched();
    let runs = runs_of(&rig);
    lock(&runs).insert("codex:here".to_owned());
    rig.first
        .give(vec![agent("codex:here", AgentGroup::Working, 1)]);
    assert_eq!(elsewhere_of(&rig, AT), [""; 0]);
    let reads = rig.reads();
    rig.first.give(vec![done("codex:here")]);
    lock(&runs).clear();
    assert_eq!(elsewhere_of(&rig, AT + 1), [""; 0]);
    let rows = rig.every.agents(AT + 1);
    let row = rows.iter().find(|a| a.id == "codex:here").unwrap();
    assert_eq!(row.group, AgentGroup::Completed);
    assert_eq!(rig.reads(), (reads.0 + 1, reads.1), "that tool, once");
    rig.first
        .give(vec![agent("codex:here", AgentGroup::Working, 1)]);
    rig.mark("one/rollout.jsonl");
    let later = AT + 2 * CACHE_MS;
    assert_eq!(elsewhere_of(&rig, later), ["codex:here"], "a terminal's");
}

#[test]
fn a_removed_session_is_left_off_the_delegated_list_too() {
    let rig = Rig::new();
    let removals = Arc::new(Removals::new(rig.dir.path().join("data")));
    rig.every.kept.attach_removals(removals.clone());
    lock(&rig.hidden).insert("agy:b".to_string());
    let delegated = |now| {
        let values = rig.every.delegated_values(now);
        values.len()
    };
    assert_eq!(delegated(AT), 1);
    removals.remember("agy:b", 1, []).unwrap();
    assert_eq!(delegated(AT), 0);
}

#[test]
fn a_removed_session_leaves_the_list_until_the_removal_ends() {
    let rig = Rig::new();
    let removals = Arc::new(Removals::new(rig.dir.path().join("data")));
    rig.every.kept.attach_removals(removals.clone());
    let ids = || {
        let agents = rig.every.agents_now(ANTIGRAVITY, AT);
        agents.into_iter().map(|a| a.id).collect::<Vec<_>>()
    };
    assert_eq!(ids(), ["agy:b"]);
    removals.remember("agy:b", 1, []).unwrap();
    assert!(ids().is_empty());
    removals.forget("agy:b").unwrap();
    assert_eq!(ids(), ["agy:b"]);
}

#[test]
fn a_row_says_why_its_last_turn_failed_to_the_apps_and_the_phone() {
    let rig = Rig::watched();
    rig.first.give(vec![done("codex:a")]);
    let failures = Arc::new(TurnFailures::default());
    rig.every.attach_failures(failures.clone());
    let why = |now: i64| {
        let listed = rig.every.values(now);
        let listed = listed.iter().find(|r| r["id"] == "codex:a").expect("a row");
        let phone = rig.every.rows(now);
        let phone = phone.iter().find(|r| r.id == "codex:a").expect("a row");
        assert_eq!(listed["turnFailed"].as_str(), phone.turn_failed.as_deref());
        phone.turn_failed.clone()
    };
    assert_eq!(why(AT), None);
    failures.failed("codex:a", "rate limited", AT);
    assert_eq!(why(AT + 1).as_deref(), Some("rate limited"));
    failures.started("codex:a");
    assert_eq!(why(AT + 2), None);
}
