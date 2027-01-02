use super::*;
use crate::delegate::command::{run_with, Context, RecordTo};
use crate::delegate::outcome::NO_TURN;
use crate::delegate::pool::Pool;
use crate::delegate::quota_switch::QuotaSwitch;
use crate::delegate::record::{self, Delegation};
use crate::delegate::test_support::{rig, Rig};
use crate::tools::acp::fake::{FakeHandle, FakeSpawner as AcpFake, Responder};
use crate::tools::codex::fake::{FakeRun, FakeSpawner};
use crate::tools::codex::plan::TurnSpec;
use crate::tools::codex::process::{SpawnError, ToolProcess, ToolSpawner};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

const NOW: f64 = 1_800_000_000.0;
const CODEX: &str = r#"{"models":[{"slug":"gpt-6-astra","priority":1,"visibility":"list","supported_reasoning_levels":[{"effort":"xhigh"}]}]}"#;
const AGY: &str = "gemini-4-hydrogen-high\tH\n";
const ROLES: &str = r#"{"codex":{"picks":[{"model":"gpt-6-astra","effort":"xhigh","roles":["code"]}]},"antigravity":{"picks":[{"model":"gemini-4-hydrogen","effort":"high","roles":["code"]}]}}"#;
const LIMIT: &str = r#"{"type":"turn.failed","error":{"message":"You've hit your usage limit."}}"#;
const SAID: &str = r#"{"type":"item.completed","item":{"type":"agent_message","text":"Built."}}"#;
const DONE: &str = r#"{"type":"turn.completed","usage":{"input_tokens":10,"output_tokens":5}}"#;
const STALLS: &str = "agy --write --no-checks --json --stall 0.005 --timeout 60 -- build";
const HITS: &str = "codex --no-checks --json --timeout 60 -- build";

struct Logins {
    rows: Mutex<Vec<(Tool, PoolAccount)>>,
    next: Option<&'static str>,
    lock: PathBuf,
    held: Arc<Mutex<Vec<bool>>>,
}

fn is_held(lock: &Path) -> bool {
    try_gate(lock, Tool::Codex, true).is_err()
}

impl Pool for Logins {
    fn accounts(&self, tool: Tool, _: Instant) -> Vec<PoolAccount> {
        if tool == Tool::Codex {
            self.held.lock().unwrap().push(is_held(&self.lock));
        }
        let rows = self.rows.lock().unwrap();
        let own = rows.iter().filter(|(of, _)| *of == tool);
        own.map(|(_, row)| row.clone()).collect()
    }
}

impl QuotaSwitch for Logins {
    fn current(&self, tool: Tool, _: Instant) -> Option<AccountQuota> {
        let rows = self.rows.lock().unwrap();
        let mut own = rows.iter().filter(|(of, _)| *of == tool);
        own.find(|(_, row)| row.active)
            .map(|(_, row)| AccountQuota {
                account: row.id.clone(),
                hits: Vec::new(),
            })
    }

    fn report(&self, _: Tool, _: Report, _: Instant) -> Progress {
        let Some(next) = self.next else {
            return Progress::Ignored;
        };
        for (_, row) in self.rows.lock().unwrap().iter_mut() {
            row.active = row.id == next;
        }
        Progress::Switched {
            account: next.into(),
        }
    }
}

fn login(id: &str, session: f64, jobs: u32) -> PoolAccount {
    PoolAccount {
        id: id.into(),
        label: id.into(),
        active: id.starts_with("in-use"),
        reachable: true,
        session: Some(session),
        week: Some(20.0),
        jobs,
        ..PoolAccount::default()
    }
}

fn silent() -> Responder {
    Arc::new(|message: &Value, handle: &FakeHandle| {
        let id = message["id"].clone();
        let reply =
            |result: Value| handle.push(&json!({"jsonrpc": "2.0", "id": id, "result": result}));
        match message.get("method").and_then(Value::as_str) {
            Some("initialize") => reply(json!({})),
            Some("session/new") => reply(json!({"sessionId": "s9", "configOptions": []})),
            _ => {}
        }
    })
}

#[derive(Clone, Debug)]
struct AtStart {
    held: bool,
    counted_under_the_lock: bool,
    record: Option<Delegation>,
}

struct Looking {
    inner: Arc<FakeSpawner>,
    lock: PathBuf,
    records: PathBuf,
    held: Arc<Mutex<Vec<bool>>>,
    starts: Arc<Mutex<Vec<AtStart>>>,
}

impl ToolSpawner for Looking {
    fn spawn(&self, spec: &TurnSpec) -> Result<Arc<dyn ToolProcess>, SpawnError> {
        self.starts.lock().unwrap().push(AtStart {
            held: is_held(&self.lock),
            counted_under_the_lock: self.held.lock().unwrap().last() == Some(&true),
            record: record::read_all(&self.records).pop(),
        });
        self.inner.spawn(spec)
    }
}

struct Desk {
    rig: Rig,
    lock: PathBuf,
    records: PathBuf,
    starts: Arc<Mutex<Vec<AtStart>>>,
}

impl Desk {
    fn new(rows: Vec<(Tool, PoolAccount)>, next: Option<&'static str>) -> Desk {
        let mut rig = rig(AcpFake::with_responder(silent()));
        std::fs::create_dir_all(&rig.deps.codex_home).unwrap();
        std::fs::write(rig.deps.codex_home.join("models_cache.json"), CODEX).unwrap();
        rig.deps.capture = Arc::new(|_, _| Some(AGY.to_string()));
        let file = rig.root.join("roles.json");
        std::fs::write(&file, ROLES).unwrap();
        rig.deps.catalog_file = Some(file);
        let lock = rig.root.join("quota").join("choosing");
        let records = rig.root.join("records");
        let held: Arc<Mutex<Vec<bool>>> = Arc::default();
        let starts: Arc<Mutex<Vec<AtStart>>> = Arc::default();
        let logins = Arc::new(Logins {
            rows: Mutex::new(rows),
            next,
            lock: lock.clone(),
            held: held.clone(),
        });
        rig.deps.pool = Some(logins.clone());
        rig.deps.quota_switch = Some(logins);
        rig.deps.quota = Some(quota::Source {
            dir: rig.root.join("quota"),
            clock: || NOW,
        });
        rig.deps.codex = Arc::new(Looking {
            inner: rig.codex.clone(),
            lock: lock.clone(),
            records: records.clone(),
            held,
            starts: starts.clone(),
        });
        rig.deps.new_choice = true;
        Desk {
            rig,
            lock,
            records,
            starts,
        }
    }

    fn run(&self, args: &str) -> Outcome {
        let ctx = Context {
            cwd: &self.rig.folder,
            home: Some(&self.rig.root),
            depth: None,
            record: Some(RecordTo {
                dir: &self.records,
                parent_session: "parent-1",
                parent_cwd: "work",
                pid: std::process::id(),
            }),
        };
        let watch = Watch {
            tick: Duration::from_millis(10),
            ..Watch::real(None)
        };
        let args: Vec<String> = args.split(' ').map(String::from).collect();
        let (mut out, mut err) = (Vec::new(), Vec::new());
        let deps = self.rig.deps.clone();
        run_with(&args, &ctx, deps, &watch, &mut out, &mut err);
        let out = String::from_utf8_lossy(&out).into_owned();
        crate::delegate::outcome::from_json(&out).expect("an outcome")
    }

    fn starts(&self) -> Vec<AtStart> {
        self.starts.lock().unwrap().clone()
    }
}

fn names_the_wait(out: &Outcome) {
    let told = format!("--waiting-since {NOW:.0}");
    let named = out.warnings.iter().filter(|said| said.contains(&told));
    assert_eq!(named.count(), 1, "{out:?}");
}

#[test]
fn a_job_that_never_gets_its_turn_is_refused_by_the_end_of_the_command() {
    let free = vec![(Tool::Codex, login("in-use", 10.0, 0))];
    let mut desk = Desk::new(free, None);
    desk.rig.codex.push(FakeRun::ok(&[SAID, DONE]));
    let other = try_gate(&desk.lock, Tool::Codex, true).unwrap();
    let asked = Instant::now();
    desk.rig.deps.until = Some(asked + Duration::from_millis(300));
    let out = desk.run(HITS);
    assert!(asked.elapsed() < Duration::from_secs(30));
    assert_eq!(out.code.as_deref(), Some(NO_TURN), "{out:?}");
    let word = crate::words::delegate::choice_no_turn();
    assert_eq!(out.error.as_deref(), Some(word));
    assert!(out.never_started(), "{out:?}");
    assert!(desk.starts().is_empty());
    desk.rig.deps.new_choice = false;
    desk.rig.deps.until = None;
    assert_eq!(desk.run(HITS).reply, "Built.");
    drop(other);
}

#[test]
fn a_lock_that_cannot_be_opened_refuses_too() {
    let free = vec![(Tool::Codex, login("in-use", 10.0, 0))];
    let desk = Desk::new(free, None);
    std::fs::create_dir_all(desk.lock.parent().unwrap()).unwrap();
    std::fs::write(&desk.lock, "in the way").unwrap();
    let out = desk.run(HITS);
    assert_eq!(out.code.as_deref(), Some(NO_TURN), "{out:?}");
    let word = crate::words::delegate::choice_turn_closed();
    assert_eq!(out.error.as_deref(), Some(word));
    assert!(desk.starts().is_empty());
}

fn stalls_beside(codex: PoolAccount) -> Desk {
    let rows = vec![
        (Tool::Agy, login("in-use-agy", 10.0, 0)),
        (Tool::Codex, codex),
    ];
    Desk::new(rows, None)
}

#[test]
fn a_stalled_job_that_moves_is_counted_on_the_tool_that_runs_before_the_next_may_choose() {
    let desk = stalls_beside(login("in-use-codex", 10.0, 0));
    desk.rig.codex.push(FakeRun::ok(&[SAID, DONE]));
    let out = desk.run(STALLS);
    let starts = desk.starts();
    assert_eq!(starts.len(), 1, "{out:?}");
    assert!(starts[0].counted_under_the_lock, "{starts:?}");
    assert!(!starts[0].held, "the next job may choose");
    let job = starts[0].record.clone().expect("a record");
    assert_eq!(job.tool, Tool::Codex.raw());
    assert_eq!(job.account.as_deref(), Some("in-use-codex"));
    assert_eq!(job.model.as_deref(), Some("gpt-6-astra"));
    assert_eq!(job.session, None);
    let kept = record::read_all(&desk.records);
    assert_eq!(kept.len(), 1, "{kept:?}");
    assert_eq!(kept[0].earlier_plans[0].account, "in-use-agy");
    assert!(kept[0].earlier.unknown, "the first tool may have written");
}

#[test]
fn a_stalled_job_moves_only_when_it_gets_its_turn_on_the_other_tool() {
    let mut desk = stalls_beside(login("in-use-codex", 10.0, 0));
    desk.rig.codex.push(FakeRun::ok(&[SAID, DONE]));
    let other = try_gate(&desk.lock, Tool::Codex, true).unwrap();
    desk.rig.deps.until = Some(Instant::now() + Duration::from_secs(2));
    let out = desk.run(STALLS);
    assert!(desk.starts().is_empty(), "{out:?}");
    assert!(out.quiet_secs.is_some(), "{out:?}");
    drop(other);
}

#[test]
fn a_stalled_job_that_finds_no_room_says_so_and_since_when_it_waits() {
    let out = stalls_beside(login("in-use-codex", 62.0, 3)).run(STALLS);
    assert!(out.quiet_secs.is_some(), "{out:?}");
    names_the_wait(&out);
    let rows = vec![
        (Tool::Agy, login("in-use-agy", 10.0, 0)),
        (Tool::Agy, login("other", 62.0, 3)),
    ];
    let desk = Desk::new(rows, None);
    let file = desk.rig.deps.settings_file().unwrap();
    let mut store = crate::settings::Settings::open(&file).unwrap();
    store.set("delegateCodex", json!(false)).unwrap();
    names_the_wait(&desk.run(STALLS));
}

fn hits_its_limit(next: PoolAccount, new_choice: bool) -> (Outcome, Vec<AtStart>) {
    let rows = vec![(Tool::Codex, login("in-use", 10.0, 0)), (Tool::Codex, next)];
    let mut desk = Desk::new(rows, Some("other"));
    desk.rig.deps.new_choice = new_choice;
    desk.rig.codex.push(FakeRun::ok(&[LIMIT]).exiting(1));
    desk.rig.codex.push(FakeRun::ok(&[SAID, DONE]));
    (desk.run(HITS), desk.starts())
}

#[test]
fn a_job_at_its_limit_goes_on_only_where_the_new_choice_sees_room() {
    let (out, starts) = hits_its_limit(login("other", 10.0, 0), true);
    assert_eq!(out.reply, "Built.", "{out:?}");
    assert_eq!(out.retried_on.as_deref(), Some("other"));
    assert_eq!(starts.len(), 2);
    assert!(starts[1].counted_under_the_lock, "{starts:?}");
    assert!(!starts[1].held, "the next job may choose");
    let job = starts[1].record.clone().expect("a record");
    assert_eq!(job.account.as_deref(), Some("other"));

    let (out, starts) = hits_its_limit(login("other", 62.0, 3), true);
    assert_eq!(starts.len(), 1, "{out:?}");
    assert!(out.limit_used_up, "{out:?}");
    names_the_wait(&out);

    let (out, starts) = hits_its_limit(login("other", 62.0, 3), false);
    assert_eq!(starts.len(), 2, "as before");
    assert_eq!(out.reply, "Built.", "{out:?}");
}

fn beside_a_login_in_use(tool: Tool, free: PoolAccount) -> (Desk, std::fs::File) {
    let soon = PoolAccount {
        week_resets_at: Some(NOW + 3_600.0),
        ..login("soon", 10.0, 0)
    };
    let rows = vec![
        (tool, login("in-use", 10.0, 0)),
        (Tool::Codex, soon),
        (Tool::Codex, free),
    ];
    let desk = Desk::new(rows, Some("other"));
    let dir = seat_dir(&desk.rig.root.join("quota"), Tool::Codex, "soon").unwrap();
    (desk, try_gate(&dir, Tool::Codex, true).unwrap())
}

#[test]
fn a_job_goes_on_beside_a_login_that_another_job_uses() {
    let (desk, _seat) = beside_a_login_in_use(Tool::Codex, login("other", 10.0, 0));
    desk.rig.codex.push(FakeRun::ok(&[LIMIT]).exiting(1));
    desk.rig.codex.push(FakeRun::ok(&[SAID, DONE]));
    let out = desk.run(HITS);
    assert_eq!(out.reply, "Built.", "{out:?}");
    assert_eq!(out.retried_on.as_deref(), Some("other"));

    let free = PoolAccount {
        active: true,
        ..login("other", 10.0, 0)
    };
    let (desk, _seat) = beside_a_login_in_use(Tool::Agy, free);
    desk.rig.codex.push(FakeRun::ok(&[SAID, DONE]));
    let out = desk.run(STALLS);
    assert_eq!(out.reply, "Built.", "{out:?}");
    assert_eq!(out.retried_on.as_deref(), Some("other"));
}

#[test]
fn a_job_says_when_other_jobs_use_every_login_it_could_go_on_with() {
    for (tool, args) in [(Tool::Codex, HITS), (Tool::Agy, STALLS)] {
        let off = PoolAccount {
            active: tool == Tool::Agy,
            off: true,
            ..login("other", 10.0, 0)
        };
        let (desk, _seat) = beside_a_login_in_use(tool, off);
        desk.rig.codex.push(FakeRun::ok(&[LIMIT]).exiting(1));
        let out = desk.run(args);
        let word = crate::words::delegate::choice_logins_taken().to_string();
        assert!(out.warnings.contains(&word), "{out:?}");
        assert_eq!(out.retried_on, None);
    }
}

struct Unlisted;

impl Pool for Unlisted {
    fn accounts(&self, _: Tool, _: Instant) -> Vec<PoolAccount> {
        Vec::new()
    }
}

impl QuotaSwitch for Unlisted {
    fn current(&self, _: Tool, _: Instant) -> Option<AccountQuota> {
        Some(AccountQuota {
            account: "in-use".into(),
            hits: Vec::new(),
        })
    }

    fn report(&self, _: Tool, _: Report, _: Instant) -> Progress {
        Progress::Switched {
            account: "other".into(),
        }
    }
}

#[test]
fn a_job_whose_pool_lists_no_logins_goes_on_at_its_limit_as_before() {
    for new_choice in [false, true] {
        let hits = |switched: bool| {
            let rows = ["in-use", "other"].map(|id| (Tool::Codex, login(id, 10.0, 0)));
            let mut desk = Desk::new(rows.to_vec(), Some("other"));
            desk.rig.deps.pool = Some(Arc::new(Unlisted));
            if !switched {
                desk.rig.deps.quota_switch = Some(Arc::new(Unlisted));
            }
            desk.rig.deps.new_choice = new_choice;
            desk.rig.codex.push(FakeRun::ok(&[LIMIT]).exiting(1));
            desk.rig.codex.push(FakeRun::ok(&[SAID, DONE]));
            (desk.run(HITS), desk.starts().len())
        };
        let (out, starts) = hits(true);
        assert_eq!(starts, 2, "new choice: {new_choice}, {out:?}");
        assert_eq!(out.reply, "Built.", "{out:?}");
        assert_eq!(out.retried_on.as_deref(), Some("other"));
        let (out, starts) = hits(false);
        assert_eq!(starts, 1, "its full login is still in use: {out:?}");
    }
}
