use super::*;
use crate::accounts::ids::AccountIds;
use crate::delegate::command::{run_with, Context, RecordTo};
use crate::delegate::outcome::Outcome;
use crate::delegate::pool::PoolAccount;
use crate::delegate::quota_switch::{AccountQuota, Progress, QuotaSwitch, Report};
use crate::delegate::record::{self, Delegation, Recorder};
use crate::delegate::test_support::{rig, Rig};
use crate::delegate::watchdog::Watch;
use crate::providers::ProviderId;
use crate::tools::acp::fake::FakeSpawner as AcpFake;
use crate::tools::codex::fake::{FakeRun, FakeSpawner as CodexFake};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;

const WAIT: Duration = Duration::from_secs(10);

struct Rising {
    ran: Arc<CodexFake>,
    active: bool,
    told: mpsc::Sender<()>,
}

impl Pool for Rising {
    fn accounts(&self, tool: Tool, _: Instant) -> Vec<PoolAccount> {
        let more = if self.ran.specs().is_empty() {
            0.0
        } else {
            4.0
        };
        let seat = PoolAccount {
            id: "work".into(),
            label: "work@example.com".into(),
            active: self.active,
            reachable: true,
            session: Some(10.0 + more),
            week: Some(20.0 + more / 4.0),
            read_at: Some(900.0 + more),
            ..PoolAccount::default()
        };
        let _ = self.told.send(());
        (tool == Tool::Codex).then_some(seat).into_iter().collect()
    }
}

fn ready(active: bool) -> Rig {
    let mut rig = rig(AcpFake::new());
    rig.codex.push(FakeRun::ok(&[
        r#"{"type":"thread.started","thread_id":"019e-s1"}"#,
        r#"{"type":"item.completed","item":{"id":"i1","type":"agent_message","text":"Read."}}"#,
        r#"{"type":"turn.completed","usage":{"input_tokens":1,"output_tokens":1}}"#,
    ]));
    let (told, read) = mpsc::channel();
    rig.codex.on_spawn(Box::new(move || {
        let _ = read.recv_timeout(WAIT);
    }));
    rig.deps.pool = Some(Arc::new(Rising {
        ran: rig.codex.clone(),
        active,
        told,
    }));
    rig
}

fn run(rig: &Rig, more: &[&str]) -> Delegation {
    let dir = rig.root.join("data/delegations");
    let ctx = Context {
        cwd: &rig.folder,
        home: Some(&rig.root),
        depth: None,
        record: Some(RecordTo {
            dir: &dir,
            parent_session: "parent-1",
            parent_cwd: "/work/app",
            pid: std::process::id(),
        }),
    };
    let watch = Watch {
        tick: Duration::from_millis(10),
        ..Watch::real(None)
    };
    let mut args: Vec<String> = vec!["codex".into(), "--timeout".into(), "60".into()];
    args.extend(more.iter().map(|arg| arg.to_string()));
    args.extend(["--".to_string(), "read this".to_string()]);
    let (mut out, mut err) = (Vec::new(), Vec::new());
    run_with(&args, &ctx, rig.deps.clone(), &watch, &mut out, &mut err);
    let mut records = record::read_all(&dir);
    assert_eq!(records.len(), 1, "{}", String::from_utf8_lossy(&err));
    records.remove(0)
}

#[test]
fn a_finished_job_keeps_what_its_plan_had_used_before_and_after() {
    for new_choice in [false, true] {
        let mut rig = ready(true);
        rig.deps.new_choice = new_choice;
        let job = run(&rig, &[]);
        let (start, end) = (job.use_at_start.unwrap(), job.use_at_end.unwrap());
        assert_eq!((start.session, start.week), (Some(10.0), Some(20.0)));
        assert_eq!((end.session, end.week), (Some(14.0), Some(21.0)));
        assert_eq!((start.read_at, end.read_at), (Some(900.0), Some(904.0)));
        assert_eq!(start.account, "work");
        assert!(!start.chat, "the person chats in another tool");
    }
}

#[test]
fn a_plan_the_person_chats_on_is_marked() {
    let mut rig = ready(true);
    rig.deps.caller_tool = Some(Tool::Codex);
    let job = run(&rig, &[]);
    assert!(job.use_at_start.unwrap().chat);
    assert!(job.use_at_end.unwrap().chat);
}

#[test]
fn a_job_without_readings_is_logged_as_before() {
    let mut rig = ready(false);
    let job = run(&rig, &[]);
    assert_eq!((job.use_at_start, job.use_at_end), (None, None));
    rig = ready(true);
    rig.deps.pool = None;
    let job = run(&rig, &[]);
    let text = serde_json::to_string(&job).unwrap();
    assert!(!text.contains("useAt"), "{text}");
    assert!(!text.contains("image"), "{text}");
    let old: Delegation = serde_json::from_str(&text).unwrap();
    assert_eq!(old, job);
}

#[test]
fn a_job_that_makes_an_image_is_logged_as_one() {
    let rig = ready(true);
    let made = |write: bool, out: Option<&str>, media: &[&str]| {
        let dir = rig
            .root
            .join(format!("log-{write}-{}-{}", out.is_some(), media.len()));
        let mut options = rig.options(Tool::Codex, "draw");
        options.write = write;
        options.out = out.map(String::from);
        let record = Delegation::new("parent", "", &options, 1.0, std::process::id());
        let recorder = Recorder::start(&dir, record, 1.0);
        let mut outcome = Outcome::new(Tool::Codex);
        outcome.media = media.iter().map(|file| file.to_string()).collect();
        recorder.finish(&outcome, false, 2.0);
        record::read_all(&dir)[0].image
    };
    assert!(made(false, Some("pictures"), &[]));
    assert!(made(false, None, &["a.png"]));
    assert!(!made(true, None, &["a.png"]));
    assert!(!made(true, Some("pictures"), &[]), "it writes code");
    assert!(!made(false, None, &[]));
}

struct Waiting {
    ran: Arc<CodexFake>,
    dir: PathBuf,
    asked: Mutex<Vec<[bool; 2]>>,
}

impl Pool for Waiting {
    fn accounts(&self, tool: Tool, _: Instant) -> Vec<PoolAccount> {
        let ran = || !self.ran.specs().is_empty();
        let kept = !record::read_all(&self.dir).is_empty();
        let until = Instant::now() + READ_WITHIN;
        while !ran() && Instant::now() < until {
            std::thread::yield_now();
        }
        self.asked.lock().unwrap().push([kept, ran()]);
        let rising = Rising {
            ran: self.ran.clone(),
            active: true,
            told: mpsc::channel().0,
        };
        rising.accounts(tool, until)
    }
}

#[test]
fn a_job_is_on_record_and_runs_while_its_plan_is_still_being_read() {
    let mut rig = ready(true);
    let pool = Arc::new(Waiting {
        ran: rig.codex.clone(),
        dir: rig.root.join("data/delegations"),
        asked: Mutex::default(),
    });
    rig.deps.pool = Some(pool.clone());
    let job = run(&rig, &[]);
    let asked = pool.asked.lock().unwrap().clone();
    assert_eq!(asked[0], [true, true], "{asked:?}");
    assert!(job.use_at_start.is_some() && job.use_at_end.is_some());
}

struct Moves {
    ran: Arc<CodexFake>,
    hit: AtomicBool,
}

impl QuotaSwitch for Moves {
    fn current(&self, _: Tool, _: Instant) -> Option<AccountQuota> {
        let on = match self.hit.load(Ordering::SeqCst) {
            true => "second",
            false => "first",
        };
        Some(AccountQuota {
            account: on.into(),
            hits: Vec::new(),
        })
    }

    fn report(&self, _: Tool, _: Report, _: Instant) -> Progress {
        self.hit.store(true, Ordering::SeqCst);
        Progress::Switched {
            account: "second".into(),
        }
    }
}

impl Pool for Moves {
    fn accounts(&self, _: Tool, _: Instant) -> Vec<PoolAccount> {
        let ran = self.ran.specs().len();
        let hit = self.hit.load(Ordering::SeqCst);
        let seat = |id: &str, active: bool, used: f64| PoolAccount {
            id: id.into(),
            active,
            reachable: true,
            session: Some(used),
            session_resets_at: Some(9_000.0),
            ..PoolAccount::default()
        };
        vec![
            seat("first", !hit, if ran == 0 { 80.0 } else { 100.0 }),
            seat("second", hit, if ran < 2 { 10.0 } else { 14.0 }),
        ]
    }
}

#[test]
fn a_job_that_moves_at_a_limit_has_a_reading_on_each_plan() {
    let mut rig = rig(AcpFake::new());
    let started = r#"{"type":"thread.started","thread_id":"019e-s1"}"#;
    rig.codex
        .push(FakeRun::ok(&[started]).stderr("Out of credits").exiting(1));
    rig.codex.push(FakeRun::ok(&[
        started,
        r#"{"type":"item.completed","item":{"id":"i1","type":"agent_message","text":"Read."}}"#,
        r#"{"type":"turn.completed","usage":{"input_tokens":1,"output_tokens":1}}"#,
    ]));
    let moves = Arc::new(Moves {
        ran: rig.codex.clone(),
        hit: AtomicBool::new(false),
    });
    rig.deps.pool = Some(moves.clone());
    rig.deps.quota_switch = Some(moves);
    let job = run(&rig, &[]);
    assert_eq!(job.account.as_deref(), Some("second"));
    let left = &job.earlier_plans[0];
    let used = |seen: &Option<PlanUse>| seen.as_ref().and_then(|seen| seen.session);
    assert_eq!(left.account, "first");
    assert_eq!(used(&left.end), Some(100.0));
    assert!(left.start.is_some() && left.began <= left.ended);
    assert!(left.ended <= job.ended.unwrap());
    let (start, end) = (job.use_at_start.unwrap(), job.use_at_end.unwrap());
    assert_eq!(
        (start.account.as_str(), end.account.as_str()),
        ("second", "second")
    );
    assert_eq!(
        (end.session, end.session_resets_at),
        (Some(14.0), Some(9_000.0))
    );
}

#[test]
fn a_move_before_the_first_plan_is_known_leaves_earlier_runs_alone() {
    let rig = ready(false);
    let dir = rig.root.join("log");
    let mut options = rig.options(Tool::Codex, "read");
    options.session = Some("s1".into());
    let mut before = Delegation::new("parent", "", &options, 1.0, std::process::id());
    before.account = Some("old".into());
    before.ended = Some(2.0);
    record::write(&dir, &before).unwrap();
    let again = Delegation::new("parent", "", &options, 3.0, std::process::id());
    let recorder = Arc::new(Recorder::start(&dir, again, 3.0));
    let meter = Meter::open(Gauge::of(&rig.deps), recorder, Tool::Codex);
    meter.on_plan(Tool::Codex, Some("work"));
    meter.on_plan(Tool::Codex, Some("work"));
    meter.close();
    let job = record::read_all(&dir).remove(0);
    let plans: Vec<(&str, bool)> = job
        .earlier_plans
        .iter()
        .map(|left| (left.account.as_str(), left.start.is_some()))
        .collect();
    assert_eq!(plans, [("old", false), ("", false)]);
    assert_eq!(job.use_at_end.unwrap().account, "work");
}

#[test]
fn a_job_on_a_named_account_logs_that_account_and_its_readings() {
    let mut rig = ready(false);
    let pool = rig.deps.pool.take().unwrap();
    rig.deps.plans = Some(Plans {
        pool,
        account: Some("work".into()),
    });
    let job = run(&rig, &[]);
    assert_eq!(job.account.as_deref(), Some("work"));
    let (start, end) = (job.use_at_start.unwrap(), job.use_at_end.unwrap());
    assert_eq!(
        (start.account.as_str(), end.account.as_str()),
        ("work", "work")
    );
}

#[test]
fn one_account_has_one_key_whoever_asked_for_the_job() {
    let mut rig = ready(true);
    let ids = AccountIds::in_dir(&rig.root.join("daemon"));
    let key = ids.id(ProviderId::CODEX, "work").unwrap();
    let job = run(&rig, &[]);
    assert_eq!(job.use_at_start.unwrap().account, key);
    let keys = Keys::of(&rig.root);
    assert_eq!(keys.of_account("codex", "work"), key);
    assert_eq!(keys.of_account("codex", &key), key);
    rig.deps.pool = None;
    assert_ne!(keys.of_account("claude", "work"), key);
}
