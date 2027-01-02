use super::*;
use crate::delegate::command::{run_with, Context, RecordTo};
use crate::delegate::pool::{Pool, PoolUse};
use crate::delegate::quota_switch::QuotaSwitch;
use crate::delegate::record::{Delegation, Recorder};
use crate::delegate::role_models::Asked;
use crate::delegate::test_support::{rig, Rig};
use crate::tools::acp::fake::{FakeHandle, FakeSpawner as AcpFake, Responder};
use serde_json::{json, Value};
use std::sync::{Arc, Mutex};

const NOW: f64 = 1_800_000_000.0;
const HOUR: f64 = 3_600.0;

struct Logins(Tool, Vec<PoolAccount>);

impl Pool for Logins {
    fn accounts(&self, tool: Tool, _: Instant) -> Vec<PoolAccount> {
        let own = (tool == self.0).then(|| self.1.clone());
        own.unwrap_or_default()
    }
}

impl QuotaSwitch for Logins {
    fn current(&self, _: Tool, _: Instant) -> Option<AccountQuota> {
        None
    }

    fn report(&self, _: Tool, _: Report, _: Instant) -> Progress {
        Progress::Ignored
    }
}

fn login(id: &str, session: f64, jobs: u32) -> PoolAccount {
    PoolAccount {
        id: id.into(),
        label: id.into(),
        active: id == "in-use",
        reachable: true,
        session: Some(session),
        week: Some(20.0),
        jobs,
        ..PoolAccount::default()
    }
}

fn rig_of(agy: AcpFake, tool: Tool, rows: Vec<PoolAccount>) -> Rig {
    let mut rig = rig(agy);
    let logins = Arc::new(Logins(tool, rows));
    rig.deps.pool = Some(logins.clone());
    rig.deps.quota_switch = Some(logins);
    rig.deps.quota = Some(quota::Source {
        dir: rig.root.join("quota"),
        clock: || NOW,
    });
    rig.deps.new_choice = true;
    rig
}

fn again_on(rig: &Rig, tool: Tool, avoid: &[&str]) -> Option<(String, bool)> {
    let avoid: Vec<String> = avoid.iter().map(|id| id.to_string()).collect();
    let options = rig.options(tool, "build this");
    let deadline = Instant::now() + Duration::from_secs(30);
    match other_seat(&options, &rig.deps, &avoid, deadline, true) {
        Retry::Seat(next) => Some((next.account_id()?, next.choice.private)),
        Retry::Unclean | Retry::Refused(_) | Retry::Never => None,
    }
}

#[test]
fn an_image_job_goes_on_to_a_login_by_the_pool_it_spends() {
    let other = |gemini: f64, rest: f64| {
        let pools = [("Gemini Models", gemini), ("Claude and GPT models", rest)];
        let pools = pools.map(|(name, week)| PoolUse {
            name: name.into(),
            session: Some(5.0),
            week: Some(week),
            ..PoolUse::default()
        });
        PoolAccount {
            week: Some(gemini.max(rest)),
            pools: pools.to_vec(),
            ..login("other", 5.0, 0)
        }
    };
    let moved = |other: PoolAccount, new_choice: bool| {
        let rows = vec![login("in-use", 10.0, 1), other];
        let mut rig = rig_of(AcpFake::new(), Tool::Agy, rows);
        rig.deps.new_choice = new_choice;
        again_on(&rig, Tool::Agy, &["in-use"])
    };
    let to = Some(("other".to_string(), true));
    assert_eq!(moved(other(20.0, 95.0), true), to);
    assert_eq!(moved(other(95.0, 20.0), true), None);
    assert_eq!(moved(other(20.0, 95.0), false), None);
}

#[test]
fn a_stalled_job_starts_again_only_where_the_new_choice_sees_room() {
    for tool in [Tool::Codex, Tool::Agy] {
        let moved = |jobs: u32, new_choice: bool| {
            let rows = vec![login("in-use", 10.0, 1), login("other", 62.0, jobs)];
            let mut rig = rig_of(AcpFake::new(), tool, rows);
            rig.deps.new_choice = new_choice;
            again_on(&rig, tool, &["in-use"])
        };
        let to = Some(("other".to_string(), true));
        assert_eq!(moved(0, true), to, "{tool:?}");
        assert_eq!(moved(3, true), None, "{tool:?} counts the jobs that run");
        assert_eq!(moved(3, false), to, "{tool:?} as before");
    }
}

#[test]
fn a_login_that_another_job_uses_is_passed_over_for_the_next_one() {
    let soon = PoolAccount {
        week_resets_at: Some(NOW + HOUR),
        ..login("soon", 10.0, 0)
    };
    let rows = vec![login("in-use", 10.0, 1), login("other", 10.0, 0), soon];
    let mut rig = rig_of(AcpFake::new(), Tool::Codex, rows);
    let to = |id: &str| Some((id.to_string(), true));
    assert_eq!(again_on(&rig, Tool::Codex, &["in-use"]), to("soon"));
    let quota = rig.root.join("quota");
    let seat = |id: &str| {
        let dir = seat_dir(&quota, Tool::Codex, id).unwrap();
        try_gate(&dir, Tool::Codex, true).unwrap()
    };
    let soon = seat("soon");
    assert_eq!(again_on(&rig, Tool::Codex, &["in-use"]), to("other"));
    let other = seat("other");
    let options = rig.options(Tool::Codex, "build this");
    let deadline = Instant::now() + Duration::from_secs(30);
    let none = other_seat(&options, &rig.deps, &["in-use".into()], deadline, true);
    assert!(matches!(none, Retry::Unclean), "none is left");
    drop((soon, other));
    let _soon = seat("soon");
    rig.deps.new_choice = false;
    assert_eq!(again_on(&rig, Tool::Codex, &["in-use"]), None, "as before");
}

#[test]
fn a_job_starts_again_without_a_file_of_models_as_it_did_at_first() {
    let moved = |session: f64| {
        let rows = vec![login("in-use", 10.0, 1), login("other", session, 0)];
        let mut rig = rig_of(AcpFake::new(), Tool::Codex, rows);
        rig.deps.catalog_file = None;
        again_on(&rig, Tool::Codex, &["in-use"])
    };
    assert_eq!(moved(10.0), Some(("other".to_string(), true)));
    assert_eq!(moved(100.0), None, "a full login stays closed");
}

#[test]
fn a_stalled_job_tells_the_new_choice_how_long_it_waited_and_if_it_is_urgent() {
    let moved = |asked: Asked| {
        let rows = vec![login("in-use", 74.9, 0), login("other", 10.0, 1)];
        let mut rig = rig_of(AcpFake::new(), Tool::Codex, rows);
        rig.deps.caller_tool = Some(Tool::Codex);
        rig.deps.asked = asked;
        again_on(&rig, Tool::Codex, &["other"])
    };
    let since = |hours: f64| Asked {
        waiting_since: Some(NOW - hours * HOUR),
        ..Asked::default()
    };
    let urgent = Asked {
        urgent: true,
        ..Asked::default()
    };
    let to = Some(("in-use".to_string(), false));
    assert_eq!(moved(Asked::default()), None);
    assert_eq!(moved(since(4.0)), None);
    assert_eq!(moved(since(5.0)), to);
    assert_eq!(moved(urgent), to);
}

#[test]
fn a_stalled_job_that_stays_on_its_login_is_not_counted_twice() {
    let stays = |jobs: u32, recorded: bool| {
        let rows = vec![login("in-use", 70.0, jobs)];
        let mut rig = rig_of(AcpFake::new(), Tool::Codex, rows);
        let options = rig.options(Tool::Codex, "build this");
        let mut record = Delegation::new("parent-1", "work", &options, NOW, std::process::id());
        record.account = Some("in-use".into());
        let recorder = Arc::new(Recorder::start(&rig.root.join("records"), record, NOW));
        rig.deps.recorder = recorded.then_some(recorder);
        again_on(&rig, Tool::Codex, &[])
    };
    let to = Some(("in-use".to_string(), false));
    assert_eq!(stays(1, true), to);
    assert_eq!(stays(1, false), None, "another job's");
    assert_eq!(stays(2, true), None, "its own and another's");
}

#[test]
fn a_stalled_job_holds_the_turn_to_choose_until_it_is_counted() {
    let rows = vec![login("in-use", 10.0, 1), login("other", 10.0, 0)];
    let rig = rig_of(AcpFake::new(), Tool::Codex, rows);
    let options = rig.options(Tool::Codex, "build this");
    let deadline = Instant::now() + Duration::from_secs(30);
    let free = || try_gate(&rig.root.join("quota/choosing"), Tool::Codex, true).is_ok();
    let next = other_seat(&options, &rig.deps, &["in-use".into()], deadline, true);
    assert!(matches!(next, Retry::Seat(_)));
    assert!(!free());
    drop(next);
    assert!(free());
}

fn silent(at_start: Arc<dyn Fn() + Send + Sync>) -> Responder {
    Arc::new(move |message: &Value, handle: &FakeHandle| {
        let id = message["id"].clone();
        let reply =
            |result: Value| handle.push(&json!({"jsonrpc": "2.0", "id": id, "result": result}));
        match message.get("method").and_then(Value::as_str) {
            Some("initialize") => reply(json!({})),
            Some("session/new") => {
                at_start();
                reply(json!({"sessionId": "s9", "configOptions": []}));
            }
            _ => {}
        }
    })
}

#[test]
fn the_next_job_may_choose_while_a_stalled_one_runs_again() {
    let root = notchling_core::testutil::TempDir::new("stall-turn");
    let lock = root.path("quota").join("choosing");
    let seen: Arc<Mutex<Vec<bool>>> = Arc::default();
    let told = seen.clone();
    let look = move || {
        let free = try_gate(&lock, Tool::Agy, true).is_ok();
        told.lock().unwrap().push(free);
    };
    let agy = AcpFake::with_responder(silent(Arc::new(look)));
    let mut rig = rig_of(agy, Tool::Agy, vec![login("in-use", 10.0, 0)]);
    rig.deps.quota = Some(quota::Source {
        dir: root.path("quota"),
        clock: || NOW,
    });
    let records = rig.root.join("records");
    let ctx = Context {
        cwd: &rig.folder,
        home: Some(&rig.root),
        depth: None,
        record: Some(RecordTo {
            dir: &records,
            parent_session: "parent-1",
            parent_cwd: "work",
            pid: std::process::id(),
        }),
    };
    let watch = Watch {
        tick: Duration::from_millis(10),
        ..Watch::real(None)
    };
    let args = "agy --json --stall 0.005 --timeout 60 -- build";
    let args: Vec<String> = args.split(' ').map(String::from).collect();
    let (mut out, mut err) = (Vec::new(), Vec::new());
    run_with(&args, &ctx, rig.deps.clone(), &watch, &mut out, &mut err);
    assert_eq!(*seen.lock().unwrap(), [true, true]);
}
