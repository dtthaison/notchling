use super::*;
use crate::delegate::command::{self, run, Context, RecordTo};
use crate::delegate::outcome::NO_ROOM;
use crate::delegate::quota::{self, pool_name, Source};
use crate::delegate::quota_switch::{ModelQuota, Progress, QuotaSwitch, Report};
use crate::delegate::record;
use crate::delegate::test_support::{rig, Rig};
use crate::tools::acp::fake::FakeSpawner as AcpFake;
use crate::tools::codex::fake::{FakeRun, FakeSpawner};
use crate::tools::codex::plan::TurnSpec;
use crate::tools::codex::process::{SpawnError, ToolProcess, ToolSpawner};
use serde_json::{json, Value};
use std::path::PathBuf;
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Mutex};

const NOW: f64 = 1_800_000_000.0;
const HOUR: f64 = 3_600.0;
const WAIT: Duration = Duration::from_secs(30);
const SAID: &str =
    r#"{"type":"item.completed","item":{"type":"agent_message","text":"Looks fine."}}"#;
const DONE: &str = r#"{"type":"turn.completed","usage":{"input_tokens":10,"output_tokens":5}}"#;

struct Logins {
    tool: Tool,
    rows: Vec<PoolAccount>,
    records: Vec<PathBuf>,
}

impl pool::Pool for Logins {
    fn accounts(&self, tool: Tool, _: Instant) -> Vec<PoolAccount> {
        if tool != self.tool {
            return Vec::new();
        }
        let records = self.records.iter().flat_map(|dir| record::read_all(dir));
        let open: Vec<_> = records.filter(|one| one.ended.is_none()).collect();
        let mut rows = self.rows.clone();
        for row in &mut rows {
            let own = open
                .iter()
                .filter(|one| one.account.as_ref() == Some(&row.id));
            row.jobs += own.count() as u32;
        }
        rows
    }
}

impl QuotaSwitch for Logins {
    fn current(&self, _: Tool, _: Instant) -> Option<AccountQuota> {
        Some(AccountQuota {
            account: "in-use".into(),
            hits: Vec::new(),
        })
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

fn rig_with(rows: Vec<PoolAccount>, records: Vec<PathBuf>) -> Rig {
    rig_of(Tool::Codex, rows, records)
}

fn rig_of(tool: Tool, rows: Vec<PoolAccount>, records: Vec<PathBuf>) -> Rig {
    let mut rig = rig(AcpFake::new());
    let logins = Arc::new(Logins {
        tool,
        rows,
        records,
    });
    rig.deps.pool = Some(logins.clone());
    rig.deps.quota_switch = Some(logins);
    rig.deps.quota = Some(Source {
        dir: rig.root.join("quota"),
        clock: || NOW,
    });
    rig.deps.new_choice = true;
    rig
}

fn codex(rig: &Rig, flags: &[&str], record: Option<&Path>) -> Value {
    start(rig, Tool::Codex, flags, record)
}

fn start(rig: &Rig, tool: Tool, flags: &[&str], record: Option<&Path>) -> Value {
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let ctx = Context {
        cwd: &rig.folder,
        home: Some(&rig.root),
        depth: None,
        record: record.map(|dir| RecordTo {
            dir,
            parent_session: "parent-1",
            parent_cwd: "work",
            pid: std::process::id(),
        }),
    };
    let fixed = [tool.raw(), "--timeout", "30", "--json"];
    let all = fixed.iter().chain(flags).chain(&["--", "review"]);
    let args: Vec<String> = all.map(|word| word.to_string()).collect();
    run(&args, &ctx, rig.deps.clone(), &mut out, &mut err);
    serde_json::from_slice(&out).unwrap()
}

fn refused(out: &Value, since: Option<f64>) {
    assert_eq!(out["code"], NO_ROOM, "{out}");
    let error = out["error"].as_str().unwrap();
    let named = error.contains("--waiting-since");
    assert_eq!(named, since.is_some(), "{error}");
    if let Some(since) = since {
        let told = format!("--waiting-since {since:.0}");
        assert!(error.contains(&told), "{error}");
    }
}

struct Telling {
    inner: Arc<FakeSpawner>,
    tell: Mutex<Sender<Option<Value>>>,
}

impl ToolSpawner for Telling {
    fn spawn(&self, spec: &TurnSpec) -> Result<Arc<dyn ToolProcess>, SpawnError> {
        let process = self.inner.spawn(spec);
        self.tell.lock().unwrap().send(None).unwrap();
        process
    }
}

fn eight_at_once(new_choice: bool) -> (usize, Vec<Value>) {
    let root = notchling_core::testutil::TempDir::new("start-together");
    let records: Vec<PathBuf> = (0..8)
        .map(|at| root.path(&format!("records-{at}")))
        .collect();
    let mut rig = rig_with(vec![login("in-use", 50.0, 0)], records.clone());
    rig.deps.new_choice = new_choice;
    let (tell, told): (Sender<Option<Value>>, Receiver<Option<Value>>) = channel();
    rig.deps.codex = Arc::new(Telling {
        inner: rig.codex.clone(),
        tell: Mutex::new(tell.clone()),
    });
    for _ in &records {
        rig.codex.push(FakeRun::gated(&[SAID, DONE]));
    }
    std::thread::scope(|scope| {
        for dir in &records {
            let (rig, tell) = (&rig, tell.clone());
            scope.spawn(move || {
                let out = codex(rig, &[], Some(dir));
                if out["code"] == NO_ROOM {
                    tell.send(Some(out)).unwrap();
                }
            });
        }
        let until = Instant::now() + WAIT;
        let next = || told.recv_timeout(until.saturating_duration_since(Instant::now()));
        let all: Vec<Option<Value>> = records.iter().map_while(|_| next().ok()).collect();
        for process in rig.codex.processes() {
            process.release();
        }
        assert_eq!(all.len(), 8, "{all:?}");
        let started = all.iter().filter(|one| one.is_none()).count();
        (started, all.into_iter().flatten().collect())
    })
}

#[test]
fn eight_jobs_started_at_once_on_the_login_in_use_each_count_the_ones_before_them() {
    let (started, turned_away) = eight_at_once(true);
    assert_eq!(started, 2, "{turned_away:?}");
    assert_eq!(turned_away.len(), 6);
    for out in &turned_away {
        refused(out, Some(NOW));
    }
}

#[test]
fn without_the_new_choice_a_start_is_not_checked_again() {
    assert_eq!(eight_at_once(false).0, 8);
}

#[test]
fn a_start_knows_how_long_the_job_waited_and_if_it_is_urgent() {
    let mut rig = rig_with(vec![login("in-use", 74.9, 0)], Vec::new());
    rig.deps.caller_tool = Some(Tool::Codex);
    refused(&codex(&rig, &[], None), Some(NOW));
    let since = |hours: f64| format!("{:.0}", NOW - hours * HOUR);
    let early = codex(&rig, &["--waiting-since", &since(4.0)], None);
    refused(&early, Some(NOW - 4.0 * HOUR));
    assert!(rig.codex.specs().is_empty());
    for flags in [&["--waiting-since", &since(5.0)][..], &["--urgent"]] {
        rig.codex.push(FakeRun::ok(&[SAID, DONE]));
        let out = codex(&rig, flags, None);
        assert_eq!(out["reply"], "Looks fine.", "{flags:?} {out}");
    }
}

#[test]
fn a_start_on_a_login_not_in_use_is_checked_on_that_login() {
    let full = || login("in-use", 100.0, 0);
    let rig = rig_with(vec![full(), login("other", 62.0, 1)], Vec::new());
    refused(&codex(&rig, &["--urgent"], None), None);
    let rig = rig_with(vec![full(), login("other", 10.0, 0)], Vec::new());
    let out = codex(&rig, &[], None);
    assert_eq!(out["triedAccounts"], json!(["in-use", "other"]), "{out}");
    assert_ne!(out["code"], NO_ROOM, "{out}");
}

#[test]
fn an_antigravity_start_on_the_login_in_use_is_checked_too() {
    let busy = vec![login("in-use", 62.0, 1), login("other", 10.0, 0)];
    let rig = rig_of(Tool::Agy, busy, Vec::new());
    let flags = ["--model", "gemini-4-hydrogen"];
    refused(&start(&rig, Tool::Agy, &flags, None), Some(NOW));
}

fn code_of(tool: Tool, row: &PoolAccount, new_choice: bool) -> Value {
    let mut rig = rig_of(tool, vec![row.clone()], Vec::new());
    rig.deps.new_choice = new_choice;
    rig.agy.refuse_with("gone");
    rig.codex.push(FakeRun::ok(&[SAID, DONE]));
    let out = start(&rig, tool, &[], None);
    if out["code"] != NO_ROOM {
        assert_eq!(out["skippedAccounts"].as_array().map_or(0, Vec::len), 0);
    }
    out["code"].clone()
}

#[test]
fn an_image_is_judged_by_the_pool_it_spends() {
    let row = |gemini: f64, other: f64| {
        let pools = [("Gemini Models", gemini), ("Claude and GPT models", other)];
        PoolAccount {
            week: Some(gemini.max(other)),
            pools: pools
                .map(|(name, week)| pool::PoolUse {
                    name: name.into(),
                    session: Some(5.0),
                    week: Some(week),
                    ..pool::PoolUse::default()
                })
                .to_vec(),
            ..login("in-use", 5.0, 0)
        }
    };
    assert_ne!(code_of(Tool::Agy, &row(20.0, 95.0), true), NO_ROOM);
    assert_eq!(code_of(Tool::Agy, &row(95.0, 20.0), true), NO_ROOM);
    assert_eq!(code_of(Tool::Agy, &row(20.0, 95.0), false), NO_ROOM);
}

fn resets_in(seconds: f64) -> PoolAccount {
    PoolAccount {
        session_resets_at: Some(NOW + seconds),
        ..login("in-use", 90.0, 0)
    }
}

#[test]
fn five_hours_that_are_nearly_over_hold_no_start_back() {
    for tool in [Tool::Codex, Tool::Agy] {
        assert_ne!(code_of(tool, &resets_in(600.0), true), NO_ROOM);
        assert_eq!(code_of(tool, &resets_in(2.0 * HOUR), true), NO_ROOM);
        assert_eq!(code_of(tool, &resets_in(600.0), false), NO_ROOM);
    }
}

#[test]
fn a_login_that_is_off_signed_out_or_at_a_limit_it_met_never_starts() {
    let hit = |tool: Tool| ModelQuota {
        model: None,
        out: Out {
            pool: pool_name(tool, target::spends(tool, "")).unwrap().into(),
            what: "5-hour quota used up".into(),
            resets_at: Some(NOW + 600.0),
        },
        expires_at: NOW + 600.0,
        recorded_at: Some(NOW),
    };
    for tool in [Tool::Codex, Tool::Agy] {
        let closed: [fn(&mut PoolAccount, ModelQuota); 4] = [
            |row, _| row.off = true,
            |row, _| row.signed_out = true,
            |row, _| row.reachable = false,
            |row, hit| row.hits.push(hit),
        ];
        for (at, close) in closed.iter().enumerate() {
            for used in [90.0, 20.0] {
                let mut row = resets_in(600.0);
                row.session = Some(used);
                close(&mut row, hit(tool));
                assert_eq!(code_of(tool, &row, true), NO_ROOM, "{tool:?} {at} {used}");
            }
        }
    }
}

#[test]
fn a_limit_in_the_last_reading_stops_an_image_too() {
    let rig = rig_of(Tool::Agy, vec![login("in-use", 5.0, 0)], Vec::new());
    let week = quota::Window {
        label: "Week".into(),
        percent: 97.0,
        resets_at: Some(NOW + HOUR),
        projected: false,
    };
    let reading = quota::Quota {
        fetched: NOW,
        signed_in: true,
        reached: None,
        pools: vec![quota::Pool {
            name: "Gemini Models".into(),
            windows: vec![week],
        }],
    };
    quota::save(&rig.root.join("quota"), "antigravity", &reading);
    rig.agy.refuse_with("gone");
    assert_eq!(start(&rig, Tool::Agy, &[], None)["code"], NO_ROOM);
}

#[test]
fn a_start_is_let_through_when_the_logins_cannot_be_read_again() {
    let mut rig = rig_with(vec![login("in-use", 50.0, 0)], Vec::new());
    rig.deps.pool = Some(Arc::new(Logins {
        tool: Tool::Codex,
        rows: Vec::new(),
        records: Vec::new(),
    }));
    rig.codex.push(FakeRun::ok(&[SAID, DONE]));
    assert_eq!(codex(&rig, &[], None)["reply"], "Looks fine.");
}

struct AtFirstWord {
    look: Box<dyn Fn() -> (bool, usize)>,
    seen: Option<(bool, usize)>,
    said: Vec<u8>,
}

impl std::io::Write for AtFirstWord {
    fn write(&mut self, words: &[u8]) -> std::io::Result<usize> {
        if self.seen.is_none() {
            self.seen = Some((self.look)());
        }
        self.said.extend_from_slice(words);
        Ok(words.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

#[test]
fn a_job_makes_its_map_after_it_is_counted_and_lets_the_next_one_choose() {
    counted_before_the_map(rig_with(vec![login("in-use", 10.0, 0)], Vec::new()));
}

#[test]
fn a_job_that_already_has_the_turn_keeps_it_until_it_is_counted() {
    let mut rig = rig_with(Vec::new(), Vec::new());
    (rig.deps.pool, rig.deps.quota_switch) = (None, None);
    let quota = rig.root.join("quota");
    let turn = command::turn_at(&quota, Tool::Codex, &rig.deps.stop, Instant::now() + WAIT);
    assert!(try_gate(&quota.join(CHOOSING), Tool::Codex, true).is_err());
    rig.deps.turn = turn.unwrap();
    counted_before_the_map(rig);
}

fn counted_before_the_map(mut rig: Rig) {
    std::fs::write(rig.folder.join("parser.rs"), "fn parser() {}").unwrap();
    rig.codex.push(FakeRun::ok(&[SAID, DONE]));
    let (lock, records) = (
        rig.root.join("quota").join(CHOOSING),
        rig.root.join("records"),
    );
    let counted = records.clone();
    let look = move || {
        let free = try_gate(&lock, Tool::Codex, true).is_ok();
        (free, record::read_all(&counted).len())
    };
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
    let mut err = AtFirstWord {
        look: Box::new(look),
        seen: None,
        said: Vec::new(),
    };
    let args = ["codex", "--map", "--", "review", "parser.rs"].map(String::from);
    let turn = rig.deps.turn.take();
    let deps = Deps {
        turn,
        ..rig.deps.clone()
    };
    run(&args, &ctx, deps, &mut Vec::new(), &mut err);
    let said = String::from_utf8(err.said).unwrap();
    assert!(said.starts_with("Task map saved to "), "{said}");
    assert_eq!(err.seen, Some((true, 1)), "{said}");
    let kept = record::read_all(&records);
    assert_eq!(kept[0].description, "review parser.rs");
}
