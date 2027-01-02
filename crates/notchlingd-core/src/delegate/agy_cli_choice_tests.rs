use super::*;
use crate::limits_ops_tests::TempDir;
use notchling_engine::delegate::command::turn_at;
use notchling_engine::delegate::quota_switch::try_gate;
use notchling_engine::delegate::real::{self, Folders};
use std::sync::atomic::AtomicBool;
use std::time::Instant;

const SINCE: &str = "1800000000";

fn deps_in(root: &TempDir, new_choice: bool) -> Deps {
    let home = root.path("home");
    let folders = Folders {
        codex_home: home.join("codex"),
        antigravity: home.join("agy"),
        claude_json: home.join("claude.json"),
        home,
        path: String::new(),
        network: false,
        continue_after_network: false,
        catalog_file: root.path("catalog.json"),
        quota_dir: None,
    };
    let mut deps = real::deps(&folders, Arc::new(AtomicBool::new(false)));
    deps.new_choice = new_choice;
    deps.caller_tool = Some(Tool::Codex);
    deps
}

fn job(root: &TempDir, account: &str, new_choice: bool) -> Job {
    let given = format!(
        "agy --account {account} --model gemini-4-hydrogen --write --for fix \
         --waiting-since {SINCE} -- build"
    );
    let given: Vec<String> = given.split_whitespace().map(String::from).collect();
    let deps = deps_in(root, new_choice);
    job_of(&given, &root.path("work"), &root.path("home"), &deps).unwrap()
}

fn active() -> Value {
    json!({"active": true, "id": "acct-a", "email": "a@example.com"})
}

fn limited() -> Outcome {
    let mut outcome = Outcome::new(Tool::Agy);
    outcome.error = Some("Model quota exceeded.".to_string());
    outcome
}

#[test]
fn a_named_or_automatic_login_is_asked_for_with_what_the_job_told() {
    let root = TempDir::new("agy-told");
    for account in ["auto", "b@example.com"] {
        let asked = |new_choice: bool| {
            let job = job(&root, account, new_choice);
            let mut sent = Value::Null;
            let mut call = |_: &str, args: Value| -> Result<Value, Failure> {
                sent = args;
                Ok(active())
            };
            seat(&mut call, (account, &job), &[], job.timeout).unwrap();
            sent
        };
        let told = asked(true);
        assert_eq!(told["account"], account);
        for (key, value) in [
            ("choice", json!("new")),
            ("role", json!("fix")),
            ("write", json!(true)),
            ("urgent", json!(false)),
            ("waiting_since", json!(1_800_000_000.0)),
            ("chat", json!("codex")),
        ] {
            assert_eq!(told[key], value, "{key}");
            assert!(asked(false).get(key).is_none(), "{key} with the choice off");
        }
    }
}

#[test]
fn a_refusal_passes_on_the_time_of_the_first_ask() {
    let refused = json!({"code": "limit_reached", "message": "no", "waitingSince": 1_800_000_000});
    let failure = refusal_failure(&json!({"refused": refused})).unwrap();
    assert_eq!(failure.waiting_since, Some(1_800_000_000));
}

#[test]
fn a_login_is_asked_for_in_turn_and_the_turn_is_kept_for_the_start() {
    let root = TempDir::new("agy-turn");
    let quota = root.path("quota");
    let free = || try_gate(&quota.join("choosing"), Tool::Agy, true).is_ok();
    let stop = AtomicBool::new(false);
    let until = Instant::now() + Duration::from_secs(30);
    let wait = || turn_at(&quota, Tool::Agy, &stop, until).map_err(no_turn);
    let reply = std::cell::RefCell::new(active());
    let during = std::cell::Cell::new(true);
    let answer = |_: &str, _: Value| -> Result<Value, Failure> {
        during.set(free());
        Ok(reply.borrow().clone())
    };
    let turn = Turn::default();
    let mut call = turn.hold(answer, wait);
    let asks = json!({"choice": NEW_CHOICE});
    for _ in 0..2 {
        call(DELEGATE_AGY_ACCOUNT, asks.clone()).unwrap();
        assert!(!during.get(), "others wait while it is asked");
        assert!(!free(), "and until the job is counted");
    }
    call(DELEGATE_AGY_DONE, json!({})).unwrap();
    assert!(!free());
    drop(turn.take());
    assert!(free());
    *reply.borrow_mut() = json!({"refused": {"code": "limit_reached"}});
    call(DELEGATE_AGY_ACCOUNT, asks).unwrap();
    assert!(!during.get());
    assert!(free(), "a refused job lets the next one ask");
    *reply.borrow_mut() = active();
    call(DELEGATE_AGY_ACCOUNT, json!({"account": "auto"})).unwrap();
    assert!(during.get(), "as before with the choice off");
}

#[test]
fn a_job_that_never_gets_its_turn_is_refused_without_asking() {
    let root = TempDir::new("agy-no-turn");
    let asked = std::cell::Cell::new(0);
    let answer = |_: &str, _: Value| -> Result<Value, Failure> {
        asked.set(asked.get() + 1);
        Ok(active())
    };
    let mut call = Turn::default().hold(answer, || Err(no_turn(NoTurn::Late)));
    let refused = |new_choice: bool, call: &mut Call<'_>| {
        let job = job(&root, "auto", new_choice);
        seat(call, ("auto", &job), &[], job.timeout).err()
    };
    let failure = refused(true, &mut call).expect("a refusal");
    assert_eq!(failure.exit, contract::REFUSED);
    assert_eq!(failure.reason, NO_TURN);
    let word = notchling_locale::delegate::choice_no_turn();
    assert_eq!(failure.message, word);
    let closed = no_turn(NoTurn::Closed).message;
    assert_eq!(closed, notchling_locale::delegate::choice_turn_closed());
    assert_eq!(asked.get(), 0);
    assert_eq!(refused(false, &mut call), None, "as before");
    assert_eq!(asked.get(), 1);
}

#[test]
fn a_job_that_queued_for_its_turn_still_has_the_whole_time_for_a_busy_answer() {
    let root = TempDir::new("agy-busy");
    let lease = Duration::from_millis(60);
    let busy = json!({"refused": {"code": "busy", "message": "busy"}});
    let asked = |new_choice: bool| {
        let (job, queued, turns) = (
            job(&root, "auto", new_choice),
            std::cell::Cell::new(false),
            std::cell::Cell::new(0),
        );
        let began = Instant::now();
        let queue = || {
            while !queued.get() && began.elapsed() <= lease {
                std::thread::park_timeout(lease);
            }
            queued.set(true);
        };
        let replies = std::cell::RefCell::new(vec![active(), busy.clone()]);
        let answer = |_: &str, _: Value| -> Result<Value, Failure> {
            if !new_choice {
                queue();
            }
            Ok(replies.borrow_mut().pop().unwrap_or_else(active))
        };
        let wait = || {
            turns.set(turns.get() + 1);
            queue();
            Ok(None)
        };
        let mut call = Turn::default().hold(answer, wait);
        let got = seat(&mut call, ("auto", &job), &[], lease);
        (got.is_ok(), turns.get())
    };
    assert_eq!(asked(true), (true, 1), "and it queues once");
    assert_eq!(asked(false), (false, 0), "as before");
}

#[test]
fn a_job_that_finds_no_second_login_says_why() {
    let root = TempDir::new("agy-why");
    let home = root.path("home");
    let places = Places {
        real_home: &home,
        agy_dir: &home,
        cargo_home: None,
    };
    let why = format!("no account has room; add --waiting-since {SINCE}");
    let stalled = || {
        let mut outcome = Outcome::new(Tool::Agy);
        outcome.code = Some(STALLED.into());
        outcome.quiet_secs = Some(600);
        outcome
    };
    let said = |new_choice: bool, last: Outcome| {
        let job = job(&root, "auto", new_choice);
        let mut call = |_: &str, _: Value| -> Result<Value, Failure> {
            Ok(json!({"refused": {"code": "limit_reached", "message": why}}))
        };
        let first = Seat::Active {
            id: None,
            email: "first@example.com".into(),
        };
        let runner = Runner {
            last: &|| Some(last.clone()),
            run: &mut |_: &Seat, _: Duration, _: bool| unreachable!("no login"),
            left: &|| Duration::from_secs(60),
        };
        let mut note = Vec::new();
        let code = follow_seat(&mut call, &job, (first, 1), &places, runner, &mut note);
        (code, String::from_utf8(note).unwrap())
    };
    let (code, note) = said(true, stalled());
    assert_eq!(code, 1);
    assert!(note.contains(&why), "{note}");
    let (code, note) = said(true, limited());
    assert_eq!(code, contract::BUSY);
    assert!(note.contains(&why), "{note}");
    assert_eq!(said(false, stalled()), (1, String::new()), "as before");
    assert!(!said(false, limited()).1.contains(&why), "as before");
}

#[test]
fn after_a_limit_auto_asks_the_choice_for_the_next_login_and_a_named_one_stops() {
    let root = TempDir::new("agy-limit");
    let home = root.path("home");
    let places = Places {
        real_home: &home,
        agy_dir: &home,
        cargo_home: None,
    };
    let moved = |account: &str| {
        let job = job(&root, account, true);
        let mut asked: Vec<Value> = Vec::new();
        let mut call = |_: &str, args: Value| -> Result<Value, Failure> {
            asked.push(args);
            Ok(active())
        };
        let outcomes = std::cell::RefCell::new(vec![Outcome::new(Tool::Agy), limited()]);
        let mut runs = 0;
        let mut run = |_: &Seat, _: Duration, _: bool| {
            runs += 1;
            Ok(0)
        };
        let first = Seat::Active {
            id: None,
            email: "first@example.com".into(),
        };
        let runner = Runner {
            last: &|| outcomes.borrow_mut().pop(),
            run: &mut run,
            left: &|| Duration::from_secs(60),
        };
        let code = follow_seat(
            &mut call,
            &job,
            (first, 1),
            &places,
            runner,
            &mut Vec::new(),
        );
        (code, runs, asked)
    };
    let (code, runs, asked) = moved("auto");
    assert_eq!((code, runs, asked.len()), (0, 1, 1));
    assert_eq!(asked[0]["choice"], NEW_CHOICE);
    assert_eq!(asked[0]["skip"], json!(["first@example.com"]));
    assert_eq!(asked[0]["waiting_since"], json!(1_800_000_000.0));
    let (code, runs, asked) = moved("first@example.com");
    assert_eq!((code, runs, asked.len()), (contract::BUSY, 0, 0));
}
