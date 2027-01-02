use super::*;
use crate::bots_personal_brain::Run;
use crate::bots_personal_wire::{pool_from, telling_first_ask};
use crate::bots_recipe::CancelToken;
use crate::bots_review_ports::{Delegate, ReviewRequest, Reviewer};
use crate::bots_review_real::{MakeDeps, RealReviewer, ROLE as REVIEW};
use crate::bots_verify::ReproError;
use crate::bots_verify_repro::real::DelegateWriter;
use crate::bots_verify_repro::ReproWriter;
use crate::checks_mistakes_build::{Pick, Picker, PoolPicker};
use crate::delegate_claude_seat::ClaudeCall;
use notchling_engine::delegate::options::Tool;
use notchling_engine::delegate::pool::{Pool, PoolAccount};
use notchling_engine::delegate::quota;
use notchling_engine::delegate::real::{self, Folders};
use notchling_engine::delegate::switches;
use notchling_engine::settings::Settings;
use notchling_local_api::ApiError;
use serde_json::{json, Value};
use std::cell::Cell;
use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

const NOW: f64 = 1_800_000_000.0;
const HOUR: f64 = 3_600.0;
const IN_USE: &str = "in-use";
const PICKS: &str = "code.claude=opus high; review.claude=opus high; judge.claude=opus high; \
                     code.antigravity=gemini-4-hydrogen high; \
                     review.antigravity=gemini-4-hydrogen high; \
                     judge.antigravity=gemini-4-hydrogen high; code.codex=gpt-6-sol high; \
                     review.codex=gpt-6-sol high; judge.codex=gpt-6-sol high; \
                     review-final.claude=opus high";

thread_local! {
    static CLOCK: Cell<f64> = const { Cell::new(NOW) };
    static USED: Cell<f64> = const { Cell::new(74.9) };
}

struct Logins(Tool);

impl Pool for Logins {
    fn accounts(&self, tool: Tool, _: Instant) -> Vec<PoolAccount> {
        let own = |id: &str, session: f64| PoolAccount {
            id: id.into(),
            label: id.into(),
            active: id == IN_USE,
            reachable: true,
            session: Some(session),
            week: Some(20.0),
            session_resets_at: Some(CLOCK.get() + 2.0 * HOUR),
            ..PoolAccount::default()
        };
        match tool {
            Tool::Claude => vec![own(IN_USE, USED.get())],
            other if other == self.0 => vec![own(IN_USE, 100.0)],
            _ => Vec::new(),
        }
    }
}

pub(crate) fn folders(root: &Path) -> Folders {
    Folders {
        home: root.join("home"),
        codex_home: root.join("codex"),
        antigravity: root.join("agy"),
        claude_json: root.join("claude.json"),
        path: String::new(),
        network: false,
        continue_after_network: false,
        catalog_file: root.join("catalog.json"),
        quota_dir: Some(root.join("quota")),
    }
}

pub(crate) fn set_up(root: &Path, new_choice: bool) -> MakeDeps {
    beside(root, Tool::Agy, new_choice)
}

pub(crate) fn beside(root: &Path, other: Tool, new_choice: bool) -> MakeDeps {
    std::fs::create_dir_all(root.join("codex")).unwrap();
    let models = r#"{"models":[{"slug":"gpt-6-sol","priority":1,"visibility":"list"}]}"#;
    std::fs::write(root.join("codex/models_cache.json"), models).unwrap();
    let mut settings = Settings::open(&root.join("settings.json")).unwrap();
    settings
        .set("delegateClaudeAccounts", json!([IN_USE]))
        .unwrap();
    for tool in [Tool::Codex, Tool::Agy] {
        let on = json!(tool == other);
        settings.set(switches::key_of(tool), on).unwrap();
    }
    let (made, binary) = (folders(root), root.join("claude"));
    Arc::new(move |stop| {
        let mut deps = real::deps(&made, stop);
        deps.new_choice = new_choice;
        deps.capture = Arc::new(|_, _| Some("gemini-4-hydrogen-high\tH\n".to_string()));
        deps.agy_binary = Some(made.home.join("agy-bin").display().to_string());
        deps.codex_binary = None;
        deps.claude_binary = Some(binary.clone());
        deps.pool = Some(Arc::new(Logins(other)));
        deps.quota = Some(quota::Source {
            dir: made.home.join("quota"),
            clock: || CLOCK.get(),
        });
        deps
    })
}

pub(crate) fn at(root: &Path, hours: f64) {
    CLOCK.set(NOW + hours * HOUR);
    let mut settings = Settings::open(&root.join("settings.json")).unwrap();
    let asked_at = format!("{PICKS}{}", " ".repeat((hours * 10.0) as usize));
    settings.set("costPicks", json!(asked_at)).unwrap();
}

fn found_at(root: &Path, hours: [f64; 4], ask: &dyn Fn() -> bool) -> [bool; 4] {
    hours.map(|hour| {
        at(root, hour);
        ask()
    })
}

const HOURS: [f64; 4] = [0.0, 2.5, 4.9, 5.0];
const AFTER_FIVE: [bool; 4] = [false, false, false, true];

type Told = Arc<Mutex<Vec<Value>>>;

pub(crate) fn taken_meanwhile() -> (ClaudeCall, Told) {
    let told = Told::default();
    let seen = told.clone();
    let call: ClaudeCall = Arc::new(move |op, args| {
        if op == "delegate.claude_account" {
            seen.lock().unwrap().push(args.clone());
        }
        let refused = json!({"code": "limit_reached", "message": "No room."});
        Ok::<_, ApiError>(json!({"refused": refused}))
    });
    (call, told)
}

fn request() -> ReviewRequest {
    ReviewRequest {
        repo: "o/r".into(),
        number: 7,
        head_sha: "a".repeat(40),
        base_ref: "main".into(),
        title: "t".into(),
        body: "b".into(),
        diff: "+x\n".into(),
        rules: None,
        truncated: false,
        part: None,
    }
}

#[test]
fn a_bot_that_waited_five_hours_says_so_when_it_claims_its_login() {
    let root = tempfile::tempdir().unwrap();
    let root = root.path();
    let make = set_up(root, true);
    let (call, told) = taken_meanwhile();
    let cancel = CancelToken::new();
    let reviewer =
        RealReviewer::with_deps(folders(root), make, root.join("work")).with_account(call);
    let claims = || {
        let _job = on_job("pull o/r#7");
        told.lock().unwrap().clear();
        let reviewed = reviewer.review(&request(), &cancel);
        assert!(reviewed.is_err(), "the login was taken meanwhile");
        !told.lock().unwrap().is_empty()
    };
    assert_eq!(found_at(root, HOURS, &claims), AFTER_FIVE);
    let claim = told.lock().unwrap().remove(0);
    assert_eq!(claim["role"], REVIEW, "{claim}");
    assert_eq!(claim["waiting_since"], json!(NOW), "{claim}");
    at(root, 5.5);
    assert!(claims(), "a refused claim doesn't end the wait");
    let claim = told.lock().unwrap().remove(0);
    assert_eq!(claim["waiting_since"], json!(NOW), "{claim}");
}

#[test]
fn a_bug_checks_writer_claims_under_the_role_it_was_picked_for() {
    let root = tempfile::tempdir().unwrap();
    let root = root.path();
    let make = set_up(root, true);
    let (call, told) = taken_meanwhile();
    let writer = DelegateWriter::with_deps(folders(root), make, root.join("work"), Some(call));
    at(root, 0.0);
    let (_job, budget) = (on_job("bug o/r#7"), Duration::from_secs(30));
    let wrote = writer.write(root, "t1", "brief", budget, &CancelToken::new());
    assert_eq!(wrote, Err(ReproError::NoRoom));
    let claim = told.lock().unwrap().remove(0);
    assert_eq!(claim["role"], REVIEW, "{claim}");
    assert_eq!(claim["write"], false, "{claim}");
    assert_eq!(writer.held(), None);
    USED.set(100.0);
    writer
        .write(root, "t1", "brief", budget, &CancelToken::new())
        .expect_err("the login was taken meanwhile");
    assert!(writer.held().is_some(), "asks again after a refused claim");
    told.lock().unwrap().clear();
    let full = writer.write(root, "t1", "brief", budget, &CancelToken::new());
    assert_eq!(full, Err(ReproError::NoRoom), "a full pool is no room");
    assert!(told.lock().unwrap().is_empty(), "no login to claim");
}

#[test]
fn one_jobs_wait_does_not_serve_another() {
    let root = tempfile::tempdir().unwrap();
    let root = root.path();
    let make = set_up(root, true);
    let reviewer = RealReviewer::with_deps(folders(root), make.clone(), root.join("work"));
    let picker = PoolPicker::with_deps(make.clone(), make);
    let review = || !reviewer.picks(REVIEW).is_empty();
    let build = || !picker.picks("code").is_empty();
    let bots: [&dyn Fn() -> bool; 2] = [&review, &build];
    for finds in bots {
        let asks = |job: &str| {
            let _job = on_job(job);
            finds()
        };
        at(root, 0.0);
        assert!(!asks("pull o/r#1"));
        at(root, 5.0);
        assert!(!finds(), "asked for no job");
        assert!(!asks("pull o/r#2"));
        assert!(asks("pull o/r#1"));
    }
}

#[test]
fn only_a_wait_for_room_counts() {
    let root = tempfile::tempdir().unwrap();
    let root = root.path();
    let make = set_up(root, true);
    let picker = PoolPicker::with_deps(make.clone(), make);
    let finds = |hours: f64, on: bool| {
        at(root, hours);
        let mut settings = Settings::open(&root.join("settings.json")).unwrap();
        for tool in [Tool::Claude, Tool::Agy] {
            settings.set(switches::key_of(tool), json!(on)).unwrap();
        }
        let _job = on_job("build p f");
        let room = picker.with_room("code");
        let room = room.is_ok_and(|picks| !picks.is_empty());
        assert_eq!(!picker.picks("code").is_empty(), room);
        room
    };
    assert!(!finds(0.0, false));
    assert!(!finds(5.0, true), "the tools were off until now");
    assert!(!finds(6.0, false));
    assert!(!finds(10.5, true), "the tools were off in between");
    assert!(finds(15.5, true));
}

#[test]
fn a_bot_does_not_wait_for_a_tool_it_may_not_use() {
    let root = tempfile::tempdir().unwrap();
    let root = root.path();
    for (other, at_once) in [(Tool::Codex, true), (Tool::Agy, false)] {
        let make = beside(root, other, true);
        let reviewer = RealReviewer::with_deps(folders(root), make, root.join("work"));
        at(root, 0.0);
        let picks = reviewer.picks(REVIEW);
        let claude = picks.iter().any(|pick| pick.0 == Tool::Claude.raw());
        assert_eq!(claude, at_once, "beside {other:?}: {picks:?}");
    }
}

#[test]
fn a_job_that_a_bot_starts_carries_the_first_ask_too() {
    let root = tempfile::tempdir().unwrap();
    let root = root.path();
    let since = format!("{NOW:.0}");
    let told = ["--for", "code", "--waiting-since", &since].map(String::from);
    for with_room in [false, true] {
        let started = |new_choice: bool| {
            let _job = on_job("build p f");
            let make = set_up(root, new_choice);
            let picker = PoolPicker::with_deps(make.clone(), make);
            let ask = || match with_room {
                true => picker
                    .with_room("code")
                    .is_ok_and(|picks| !picks.is_empty()),
                false => !picker.picks("code").is_empty(),
            };
            let found = found_at(root, HOURS, &ask);
            (found, picker.first_ask("code"))
        };
        let (found, first) = started(true);
        assert_eq!(found, AFTER_FIVE, "with room: {with_room}");
        assert_eq!(first, told);
        assert!(started(false).1.is_empty(), "the switch is off");
    }
}

fn first_at(asks: &FirstAsks, job: &str, hours: f64) -> Option<f64> {
    let _job = on_job(job);
    asks.of("code", NOW + hours * HOUR)
}

fn waits_at(asks: &FirstAsks, job: &str, hours: f64) {
    let _job = on_job(job);
    asks.waits("code", NOW + hours * HOUR);
}

#[test]
fn a_wait_is_kept_until_its_job_starts() {
    let asks = FirstAsks::default();
    waits_at(&asks, "one", 0.0);
    waits_at(&asks, "one", 3.0);
    waits_at(&asks, "two", 4.0);
    assert_eq!(first_at(&asks, "one", 5.0), Some(NOW));
    assert_eq!(first_at(&asks, "two", 5.0), Some(NOW + 4.0 * HOUR));
    assert_eq!(first_at(&asks, "three", 5.0), None);
    let job = on_job("one");
    assert_eq!(asks.of("review", NOW + 5.0 * HOUR), None);
    asks.starts();
    assert_eq!(asks.of("code", NOW + 5.0 * HOUR), Some(NOW), "same turn");
    drop(job);
    assert_eq!(first_at(&asks, "one", 5.0), None);
    waits_at(&asks, "one", 6.0);
    assert_eq!(first_at(&asks, "one", 7.0), Some(NOW + 6.0 * HOUR));
    assert_eq!(first_at(&asks, "two", 7.0), Some(NOW + 4.0 * HOUR));
}

#[test]
fn a_wait_ends_after_a_day_and_when_the_clock_was_set_back() {
    let asks = FirstAsks::default();
    waits_at(&asks, "one", 0.0);
    waits_at(&asks, "one", 23.0);
    assert_eq!(first_at(&asks, "one", 23.9), Some(NOW));
    assert_eq!(first_at(&asks, "one", 24.0), None);
    waits_at(&asks, "two", 30.0);
    waits_at(&asks, "two", 2.0);
    assert_eq!(first_at(&asks, "two", 7.0), Some(NOW + 2.0 * HOUR));
}

#[derive(Default)]
pub(crate) struct Waiting {
    pub(crate) asks: FirstAsks,
    pub(crate) told: Mutex<Vec<bool>>,
}

impl Waiting {
    pub(crate) fn still(&self, job: &str, role: &str) -> bool {
        let _job = on_job(job);
        self.asks.of(role, 1.0).is_some()
    }
}

impl Picker for Waiting {
    fn picks(&self, role: &str) -> Vec<Pick> {
        self.asks.waits(role, 1.0);
        let picks = [["codex", "gpt-6-sol", "high"], ["claude", "opus", "high"]];
        picks.map(|pick| pick.map(String::from).into()).to_vec()
    }

    fn first_ask(&self, role: &str) -> Vec<String> {
        let waits = self.asks.of(role, 1.0).is_some();
        self.told.lock().unwrap().push(waits);
        Vec::new()
    }

    fn started(&self) {
        self.asks.starts();
    }
}

type Seen = Arc<Mutex<Vec<Vec<String>>>>;

fn answering(replies: Vec<Value>) -> (Run, Seen) {
    let seen = Seen::default();
    let (keep, left) = (seen.clone(), Mutex::new(replies));
    let run: Run = Arc::new(move |args: &[String], _: &(dyn Fn(u32) + Sync)| {
        keep.lock().unwrap().push(args.to_vec());
        let mut left = left.lock().unwrap();
        Ok(match left.is_empty() {
            true => String::new(),
            false => left.remove(0).to_string(),
        })
    });
    (run, seen)
}

const TURN: [&str; 5] = ["delegate", "codex", "--model", "gpt-6-sol", "--json"];

fn since_of(args: &[String]) -> Option<String> {
    let at = args.iter().position(|arg| arg == "--waiting-since")?;
    args.get(at + 1).cloned()
}

fn told(seen: &Seen) -> Vec<Option<String>> {
    let seen = seen.lock().unwrap();
    seen.iter().map(|args| since_of(args)).collect()
}

fn room(marks: Value) -> Value {
    let mut pick = json!({"tool": "codex", "model": "gpt-6-sol", "effort": "high"});
    for (key, mark) in marks.as_object().into_iter().flatten() {
        pick[key] = mark.clone();
    }
    json!({"picks": [pick]})
}

#[test]
fn an_assistant_tells_the_pool_and_its_turn_when_it_first_asked() {
    let none = json!({"picks": [], "error": "nothing has room", "waitingSince": NOW as i64});
    let marked = room(json!({"role": "review", "waitingSince": NOW as i64}));
    let plain = room(json!({"role": "review"}));
    let (run, seen) = answering(vec![none, plain.clone(), marked, plain]);
    let asks = Arc::new(FirstAsks::default());
    let ask = |job: &str, hours: f64| {
        let _job = on_job(job);
        let now = NOW + hours * HOUR;
        let choices = pool_from(&run, "review", (&asks, now), &|_, _| None);
        choices.unwrap().len()
    };
    let (turns, begun) = answering(Vec::new());
    let turns = telling_first_ask(turns, asks.clone());
    let turn = |job: &str, model: &str| {
        let _job = on_job(job);
        let mut args = TURN.map(String::from);
        args[3] = model.to_string();
        turns(&args, &|_| {}).unwrap();
    };
    assert_eq!(ask("question one", 0.0), 0);
    assert_eq!(ask("action a", 5.0), 1);
    assert_eq!(ask("question one", 5.0), 1);
    turn("action a", "gpt-6-sol");
    turn("question one", "another");
    turn("question one", "gpt-6-sol");
    assert_eq!(ask("question one", 5.5), 1);
    let first = Some(format!("{NOW:.0}"));
    assert_eq!(told(&seen), [None, None, first.clone(), None]);
    assert_eq!(told(&begun), [None, None, first]);
    let begun = begun.lock().unwrap();
    let named = begun
        .iter()
        .map(|args| args.contains(&"review".to_string()));
    assert_eq!(named.collect::<Vec<_>>(), [true, false, true]);
}

#[test]
fn a_turn_that_was_refused_does_not_end_the_wait() {
    let ended = json!({"tool": "codex", "ok": false, "code": "no_room", "error": "no room"});
    let claim = json!({"error": {"reason": "no_room", "exit": 3}});
    let ran = json!({"tool": "codex", "ok": true, "reply": "done"});
    for (answer, kept) in [(ended, true), (claim, true), (ran, false)] {
        let asks = Arc::new(FirstAsks::default());
        waits_at(&asks, "question one", 0.0);
        let (turns, _) = answering(vec![answer.clone()]);
        let job = on_job("question one");
        telling_first_ask(turns, asks.clone())(&TURN.map(String::from), &|_| {}).unwrap();
        drop(job);
        let first = first_at(&asks, "question one", 5.0);
        assert_eq!(first.is_some(), kept, "{answer}");
    }
}

#[test]
fn an_assistant_says_nothing_new_with_the_switch_off() {
    let none = json!({"picks": [], "error": "no model for code"});
    let (run, seen) = answering(vec![none.clone(), none, room(json!({}))]);
    let (turns, begun) = answering(Vec::new());
    let asks = Arc::new(FirstAsks::default());
    for hours in [0.0, 5.0, 6.0] {
        let _job = on_job("question one");
        let now = NOW + hours * HOUR;
        pool_from(&run, "code", (&asks, now), &|_, _| None).unwrap();
    }
    let _job = on_job("question one");
    telling_first_ask(turns, asks)(&TURN.map(String::from), &|_| {}).unwrap();
    let seen = seen.lock().unwrap();
    assert!(seen.iter().all(|args| *args == seen[0]));
    assert_eq!(begun.lock().unwrap()[0], TURN);
}
