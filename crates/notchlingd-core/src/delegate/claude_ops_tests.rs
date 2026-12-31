use super::*;
use notchling_engine::delegate::claude_jobs::Seen;
use notchling_engine::limits::sources::{AccountInfo, LaneInfo};
use notchling_engine::limits::usage::{AccountUsage, UsageWindow};
use notchling_events::emit::{Emit, MemorySink};
use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::Mutex;

#[derive(Default)]
struct FakePids {
    starts: Mutex<HashMap<u32, u64>>,
    groups: Mutex<HashSet<u32>>,
    parents: Mutex<HashMap<u32, u32>>,
    seen: Mutex<Vec<Seen>>,
    cut: AtomicBool,
}

impl FakePids {
    fn run(&self, pid: u32, start: u64, parent: u32) {
        self.starts.lock().unwrap().insert(pid, start);
        self.parents.lock().unwrap().insert(pid, parent);
    }
    fn stop(&self, pid: u32) {
        self.starts.lock().unwrap().remove(&pid);
    }
}

impl Pids for FakePids {
    fn start_of(&self, pid: u32) -> Option<u64> {
        self.starts.lock().unwrap().get(&pid).copied()
    }
    fn group_alive(&self, pgid: u32) -> bool {
        self.groups.lock().unwrap().contains(&pgid)
    }
    fn parent_of(&self, pid: u32) -> Option<u32> {
        self.parents.lock().unwrap().get(&pid).copied()
    }
    fn scan(&self) -> Option<Vec<Seen>> {
        if self.cut.load(Ordering::SeqCst) {
            return None;
        }
        Some(self.seen.lock().unwrap().clone())
    }
}

const CLI: u32 = 4100;
const CHILD: u32 = 4200;

struct Fake {
    active: &'static str,
    lanes: Mutex<Vec<LaneInfo>>,
    opened: AtomicU32,
    closed: Mutex<Vec<String>>,
    synced: Mutex<Vec<String>>,
    close_fails: Mutex<Option<&'static str>>,
    close_tries: AtomicU32,
    acting: AtomicBool,
    sink: MemorySink,
    fetched: Mutex<f64>,
    session_of_b: Mutex<f64>,
    opus_of_b: Mutex<Option<f64>>,
    unread_b: AtomicBool,
    paused: Mutex<Vec<String>>,
    failed: Mutex<Vec<String>>,
    unopenable: Mutex<Vec<String>>,
    log: Mutex<Option<PathBuf>>,
    logged_at_work: Mutex<Vec<usize>>,
}

fn window(percent: f64) -> Option<UsageWindow> {
    Some(UsageWindow {
        percent,
        resets_at: Some(1_800_003_600.0),
    })
}

fn lane(id: &str) -> LaneInfo {
    LaneInfo {
        name: format!("lane-{id}"),
        path: format!("/lanes/{id}/"),
        account_id: id.to_string(),
        email: format!("{id}@x.com"),
        temporary: false,
    }
}

impl Fake {
    fn new(lanes: Vec<LaneInfo>) -> Fake {
        Fake {
            active: "a",
            lanes: Mutex::new(lanes),
            opened: AtomicU32::new(0),
            closed: Mutex::new(Vec::new()),
            synced: Mutex::new(Vec::new()),
            close_fails: Mutex::new(None),
            close_tries: AtomicU32::new(0),
            acting: AtomicBool::new(true),
            sink: MemorySink::new(),
            fetched: Mutex::new(1_800_000_000.0),
            session_of_b: Mutex::new(30.0),
            opus_of_b: Mutex::default(),
            unread_b: AtomicBool::new(false),
            paused: Mutex::new(Vec::new()),
            failed: Mutex::new(Vec::new()),
            unopenable: Mutex::new(Vec::new()),
            log: Mutex::default(),
            logged_at_work: Mutex::default(),
        }
    }

    fn closed(&self) -> Vec<String> {
        self.closed.lock().unwrap().clone()
    }
}

impl ClaudeSource for Fake {
    fn events(&self) -> &dyn Emit {
        &self.sink
    }
    fn sync_usage(&self) {}
    fn accounts(&self) -> Vec<notchling_engine::limits::sources::AccountInfo> {
        ["a", "b", "c"]
            .iter()
            .map(|id| AccountInfo {
                id: id.to_string(),
                email: format!("{id}@x.com"),
                needs_login: *id == "c",
            })
            .collect()
    }
    fn active_id(&self) -> Option<String> {
        Some(self.active.to_string())
    }
    fn usage(&self, id: &str) -> Option<AccountUsage> {
        let (session, week) = match id {
            "a" => (10.0, 70.0),
            "b" if !self.unread_b.load(Ordering::SeqCst) => {
                (*self.session_of_b.lock().unwrap(), 20.0)
            }
            _ => return None,
        };
        Some(AccountUsage {
            session: window(session),
            week: window(week),
            fetched: *self.fetched.lock().unwrap(),
            models: self.models_of(id),
            ..AccountUsage::default()
        })
    }
    fn lanes(&self) -> Vec<LaneInfo> {
        self.lanes.lock().unwrap().clone()
    }
    fn paused(&self, id: &str) -> Option<notchling_engine::limits::paused::Paused> {
        self.paused
            .lock()
            .unwrap()
            .iter()
            .any(|p| p == id)
            .then(|| {
                notchling_engine::limits::paused::Paused::login_expired(Some(
                    *self.fetched.lock().unwrap(),
                ))
            })
    }
    fn renewal(&self, id: &str) -> Option<notchling_engine::limits::renew::RenewState> {
        self.failed
            .lock()
            .unwrap()
            .iter()
            .any(|failed| failed == id)
            .then_some(notchling_engine::limits::renew::RenewState::Failed)
    }
    fn sign_in_failed(&self, id: &str) {
        self.failed.lock().unwrap().push(id.to_string());
    }
    fn login_worked(&self, id: &str) {
        if let Some(log) = self.log.lock().unwrap().as_ref() {
            let text = std::fs::read_to_string(log).unwrap_or_default();
            self.logged_at_work
                .lock()
                .unwrap()
                .push(text.lines().count());
        }
        self.failed.lock().unwrap().retain(|failed| failed != id);
    }
    fn switch_to(&self, _: &str) -> Result<(), String> {
        panic!("a switch was made");
    }
    fn switch_lane(&self, _: &str, _: &str) -> Result<(), String> {
        panic!("a lane was switched");
    }
    fn acting(&self) -> bool {
        self.acting.load(Ordering::SeqCst)
    }
    fn open_temporary_lane(&self, id: &str) -> Result<LaneInfo, String> {
        if self
            .unopenable
            .lock()
            .unwrap()
            .iter()
            .any(|held| held == id)
        {
            return Err("No saved login for that account.".into());
        }
        self.opened.fetch_add(1, Ordering::SeqCst);
        let mut opened = lane(id);
        opened.name = format!("new-{id}");
        opened.path = format!("/lanes/new-{id}");
        opened.temporary = true;
        self.lanes.lock().unwrap().push(opened.clone());
        Ok(opened)
    }
    fn close_temporary_lane(&self, name: &str) -> Result<bool, String> {
        self.close_tries.fetch_add(1, Ordering::SeqCst);
        if let Some(why) = *self.close_fails.lock().unwrap() {
            return Err(why.into());
        }
        let mut lanes = self.lanes.lock().unwrap();
        if !lanes.iter().any(|l| l.name == name && l.temporary) {
            return Ok(false);
        }
        self.closed.lock().unwrap().push(name.to_string());
        lanes.retain(|l| l.name != name);
        Ok(true)
    }
    fn sync_lane_login(&self, id: &str) -> Result<bool, String> {
        self.synced.lock().unwrap().push(id.to_string());
        Ok(false)
    }
    fn mark_temporary_lane(&self, name: &str, account: &str) -> Result<bool, String> {
        let mut lanes = self.lanes.lock().unwrap();
        let Some(lane) = lanes
            .iter_mut()
            .find(|l| l.name == name && l.account_id == account && !l.temporary)
        else {
            return Ok(false);
        };
        lane.temporary = true;
        Ok(true)
    }
}

fn on(list: &[&str]) -> Vec<String> {
    list.iter().map(|s| s.to_string()).collect()
}

fn picked(choice: Result<Choice, String>) -> (String, Option<String>) {
    match choice {
        Ok(Choice::On(p)) => (p.account.id, p.dir),
        Ok(Choice::Refused(r)) => panic!("refused: {}", r.code()),
        Err(e) => panic!("failed: {e}"),
    }
}

#[test]
fn room_is_the_larger_of_session_and_week() {
    let accounts = accounts_of(&Fake::new(vec![]), T0);
    let used: Vec<Option<f64>> = accounts.iter().map(|a| a.used).collect();
    assert_eq!(used, vec![Some(70.0), Some(30.0), None]);
    assert!(accounts[2].needs_login);
}

#[test]
fn the_caller_is_the_lane_whose_folder_it_runs_in_or_the_active_account() {
    let fake = Fake::new(vec![lane("b")]);
    assert_eq!(
        caller_account(&fake, Some("/lanes/b")).as_deref(),
        Some("b")
    );
    assert_eq!(
        caller_account(&fake, Some("/lanes/b/")).as_deref(),
        Some("b")
    );
    assert_eq!(
        caller_account(&fake, Some("/elsewhere")).as_deref(),
        Some("a")
    );
    assert_eq!(caller_account(&fake, None).as_deref(), Some("a"));
}

#[test]
fn auto_takes_the_other_account_with_the_most_room_and_its_lane_folder() {
    let fake = Fake::new(vec![lane("b")]);
    let (id, dir) = picked(choose(&fake, &on(&["a", "b"]), &Request::Auto, None, &[]));
    assert_eq!((id.as_str(), dir.as_deref()), ("b", Some("/lanes/b/")));
    assert_eq!(fake.opened.load(Ordering::SeqCst), 0);
}

#[test]
fn the_main_login_runs_in_the_default_folder() {
    let fake = Fake::new(vec![]);
    let (id, dir) = picked(choose(
        &fake,
        &on(&["a"]),
        &Request::Auto,
        Some("/lanes/b"),
        &[],
    ));
    assert_eq!((id.as_str(), dir), ("a", None));
}

#[test]
fn an_account_without_a_lane_gets_one_opened() {
    let fake = Fake::new(vec![]);
    let (id, dir) = picked(choose(
        &fake,
        &on(&["b"]),
        &Request::Named("b@x.com".into()),
        None,
        &[],
    ));
    assert_eq!((id.as_str(), dir.as_deref()), ("b", Some("/lanes/new-b")));
    assert_eq!(fake.opened.load(Ordering::SeqCst), 1);
}

#[test]
fn an_account_that_is_off_is_refused_and_opens_nothing() {
    let fake = Fake::new(vec![]);
    let Ok(Choice::Refused(refusal)) =
        choose(&fake, &on(&["a"]), &Request::Named("b".into()), None, &[])
    else {
        panic!("not refused");
    };
    assert_eq!(refusal.code(), "switch_off");
    assert_eq!(fake.opened.load(Ordering::SeqCst), 0);
}

const T0: f64 = 1_800_000_000.0;

struct Setup {
    dir: PathBuf,
    pub ops: ClaudeDelegate,
    fake: Arc<Fake>,
    pids: Arc<FakePids>,
}

fn setup(tag: &str, lanes: Vec<LaneInfo>, enabled: &[&str]) -> Setup {
    let dir = std::env::temp_dir().join(format!("nl-delegate-claude-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let pids = Arc::new(FakePids::default());
    pids.run(CLI, 1, 1);
    let ops = ClaudeDelegate::open(dir.clone()).with_pids(pids.clone());
    let fake = Arc::new(Fake::new(lanes));
    ops.set_source(fake.clone());
    let mut store = notchling_engine::settings::Settings::open(&dir.join(SETTINGS_FILE)).unwrap();
    store.set("delegateClaudeAccounts", json!(enabled)).unwrap();
    Setup {
        dir,
        ops,
        fake,
        pids,
    }
}

impl Setup {
    fn jobs(&self) -> Vec<Job> {
        claude_jobs::load(&claude_jobs::path(&self.dir))
    }

    fn account(&self, args: Value, now: f64) -> Value {
        self.ops.account(&args, Some(CLI), now).unwrap()
    }

    fn job(&self, args: Value, now: f64) -> String {
        self.account(args, now)["job"].as_str().unwrap().to_string()
    }

    fn started(&self, job: &str, pid: u32) -> Result<Value, ApiError> {
        self.ops
            .started(&json!({"job": job, "pid": pid}), Some(CLI))
    }

    fn done(&self, job: &str, now: f64) -> Result<Done, ApiError> {
        self.ops.done(&json!({"job": job}), Some(CLI), now)
    }

    fn exits(&self) {
        self.pids.stop(CLI);
    }
}

impl Drop for Setup {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

#[test]
fn the_op_replies_with_the_account_the_job_or_the_refusal() {
    let dir = std::env::temp_dir().join(format!("nl-delegate-claude-op-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let ops = ClaudeDelegate::open(dir.clone()).with_pids(Arc::new(FakePids::default()));
    assert!(ops.account(&json!({}), None, T0).is_err());
    ops.set_source(Arc::new(Fake::new(vec![lane("b")])));
    let none = ops.account(&json!({}), None, T0).unwrap();
    assert_eq!(none["refused"]["code"], "switch_off");
    assert!(none["refused"]["ask"]
        .as_str()
        .unwrap()
        .contains("Settings"));
    assert!(none["refused"].get("command").is_none());
    let mut store = notchling_engine::settings::Settings::open(&dir.join(SETTINGS_FILE)).unwrap();
    store
        .set("delegateClaudeAccounts", json!(["a", "b"]))
        .unwrap();
    let reply = ops
        .account(
            &json!({"account": "auto", "config_dir": "/lanes/b"}),
            None,
            T0,
        )
        .unwrap();
    assert_eq!(reply["id"], "a");
    assert!(reply["configDir"].is_null());
    let job = reply["job"].as_str().unwrap();
    assert!(job.starts_with("dj-") && job.len() == 35, "{job}");
    let reply = ops
        .account(&json!({"config_dir": "/elsewhere"}), None, T0)
        .unwrap();
    assert_eq!(reply["id"], "b");
    assert_eq!(reply["configDir"], "/lanes/b/");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_signed_out_account_asks_for_a_new_sign_in_and_has_no_command() {
    let s = setup("signed-out", vec![], &["c"]);
    let reply = s.account(json!({"account": "c"}), T0);
    assert_eq!(reply["refused"]["code"], "signed_out");
    let ask = reply["refused"]["ask"].as_str().unwrap();
    assert!(ask.contains("sign in") && ask.contains("c@x.com"), "{ask}");
    assert!(reply["refused"].get("command").is_none());
    let off = s.account(json!({"account": "b"}), T0);
    assert!(off["refused"].get("command").is_none());
    assert!(off["refused"]["ask"].as_str().unwrap().contains("Settings"));
    assert!(s.jobs().is_empty());
}

#[test]
fn the_op_refuses_while_the_claude_switch_is_off_and_opens_nothing() {
    let s = setup("switch-off", vec![], &["b"]);
    let mut store = notchling_engine::settings::Settings::open(&s.dir.join(SETTINGS_FILE)).unwrap();
    store.set("delegateClaude", json!(false)).unwrap();
    let reply = s.account(json!({}), T0);
    assert_eq!(reply["refused"]["code"], "switch_off");
    assert_eq!(s.fake.opened.load(Ordering::SeqCst), 0);
    assert!(s.jobs().is_empty());
}

#[test]
fn the_job_records_the_cli_that_asked_and_the_lane_by_name() {
    let s = setup("record", vec![], &["b"]);
    let reply = s.account(json!({"timeout_secs": 999_999_999}), T0);
    assert_eq!(reply["configDir"], "/lanes/new-b");
    let job = &s.jobs()[0];
    assert_eq!(job.lane.as_deref(), Some("new-b"));
    assert_eq!(
        job.cli,
        Some(Proc {
            pid: CLI,
            start: Some(1)
        })
    );
    assert_eq!(job.deadline, T0 + MAX_CLAUDE_TIMEOUT_SECS as f64);
}

#[test]
fn a_lane_the_job_opened_is_closed_when_the_job_is_done() {
    let s = setup("opened", vec![], &["b"]);
    let job = s.job(json!({}), T0);
    assert!(s.fake.lanes()[0].temporary);
    assert!(s.fake.closed().is_empty());
    s.done(&job, T0 + 5.0).unwrap();
    assert_eq!(s.fake.closed(), vec!["new-b".to_string()]);
    assert!(s.jobs().is_empty());
    assert!(s.fake.lanes().is_empty());
}

#[test]
fn a_lane_that_was_already_there_is_never_closed() {
    let s = setup("kept", vec![lane("b")], &["b"]);
    let job = s.job(json!({}), T0);
    s.done(&job, T0 + 5.0).unwrap();
    assert!(s.fake.closed().is_empty());
    assert_eq!(s.fake.synced.lock().unwrap().clone(), vec!["b".to_string()]);
    assert_eq!(s.fake.lanes().len(), 1);
    assert!(s.jobs().is_empty());
}

#[test]
fn two_jobs_share_the_lane_and_the_last_one_closes_it() {
    let s = setup("shared", vec![], &["b"]);
    let first = s.job(json!({}), T0);
    let second = s.job(json!({}), T0 + 1.0);
    assert_eq!(s.fake.opened.load(Ordering::SeqCst), 1);
    s.done(&first, T0 + 5.0).unwrap();
    assert!(s.fake.closed().is_empty());
    s.done(&second, T0 + 6.0).unwrap();
    assert_eq!(s.fake.closed(), vec!["new-b".to_string()]);
}

#[test]
fn a_job_past_its_deadline_keeps_its_lane_while_its_cli_runs() {
    let s = setup("deadline-cli", vec![], &["b"]);
    s.job(json!({"timeout_secs": 60}), T0);
    s.ops.sweep(T0 + 1e6);
    assert!(s.fake.closed().is_empty());
    assert_eq!(s.jobs().len(), 1);
    s.exits();
    s.ops.sweep(T0 + 1e6);
    assert_eq!(s.fake.closed(), vec!["new-b".to_string()]);
    assert!(s.jobs().is_empty());
}

#[test]
fn a_job_past_its_deadline_keeps_its_lane_while_its_child_runs() {
    let s = setup("deadline-child", vec![], &["b"]);
    let job = s.job(json!({"timeout_secs": 60}), T0);
    s.pids.run(CHILD, 7, CLI);
    s.started(&job, CHILD).unwrap();
    s.exits();
    s.ops.sweep(T0 + 1e6);
    assert!(
        s.fake.closed().is_empty(),
        "the cli died, its child runs on"
    );
    s.pids.stop(CHILD);
    s.pids.groups.lock().unwrap().insert(CHILD);
    s.ops.sweep(T0 + 1e6);
    assert!(s.fake.closed().is_empty(), "the child's group runs on");
    s.pids.groups.lock().unwrap().clear();
    s.ops.sweep(T0 + 61.0);
    assert_eq!(s.fake.closed(), vec!["new-b".to_string()]);
}

#[test]
fn done_with_a_child_group_still_running_waits_for_it() {
    let s = setup("done-group", vec![], &["b"]);
    let job = s.job(json!({}), T0);
    s.pids.run(CHILD, 7, CLI);
    s.started(&job, CHILD).unwrap();
    s.done(&job, T0 + 5.0).unwrap();
    assert!(s.fake.closed().is_empty());
    assert!(s.jobs()[0].finished);
    s.pids.stop(CHILD);
    s.ops.sweep(T0 + 6.0);
    assert_eq!(s.fake.closed(), vec!["new-b".to_string()]);
    assert!(s.jobs().is_empty());
}

#[test]
fn a_cli_that_died_before_naming_its_child_keeps_the_lane_until_the_deadline() {
    let s = setup("no-child", vec![], &["b"]);
    s.job(json!({"timeout_secs": 60}), T0);
    s.exits();
    s.ops.sweep(T0 + 61.0);
    assert!(s.fake.closed().is_empty());
    s.ops.sweep(T0 + 61.0 + claude_jobs::MARGIN_SECS);
    assert_eq!(s.fake.closed(), vec!["new-b".to_string()]);
}

#[test]
fn a_temporary_lane_with_no_job_left_is_closed_by_the_sweep() {
    let mut orphan = lane("b");
    orphan.temporary = true;
    let s = setup("orphan", vec![orphan, lane("a")], &["b"]);
    assert_eq!(s.fake.closed(), vec!["lane-b".to_string()]);
    assert_eq!(s.fake.lanes().len(), 1);
}

#[test]
fn the_sweep_waits_while_accounts_are_off() {
    let dir = std::env::temp_dir().join(format!("nl-delegate-claude-off-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let ops = ClaudeDelegate::open(dir.clone()).with_pids(Arc::new(FakePids::default()));
    let mut orphan = lane("b");
    orphan.temporary = true;
    let fake = Arc::new(Fake::new(vec![orphan]));
    fake.acting.store(false, Ordering::SeqCst);
    ops.set_source(fake.clone());
    ops.sweep(T0);
    assert_eq!(fake.close_tries.load(Ordering::SeqCst), 0);
    fake.acting.store(true, Ordering::SeqCst);
    ops.sweep(T0);
    assert_eq!(fake.closed(), vec!["lane-b".to_string()]);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_lane_that_will_not_close_keeps_its_job_and_is_tried_again_less_often() {
    let s = setup("retry", vec![], &["b"]);
    let job = s.job(json!({}), T0);
    *s.fake.close_fails.lock().unwrap() = Some("the Keychain said no");
    s.done(&job, T0 + 5.0).unwrap();
    assert!(s.fake.closed().is_empty());
    assert_eq!(s.jobs().len(), 1);
    assert_eq!(s.fake.close_tries.load(Ordering::SeqCst), 1);
    s.ops.sweep(T0 + 5.0 + FIRST_RETRY_SECS - 1.0);
    assert_eq!(s.fake.close_tries.load(Ordering::SeqCst), 1);
    s.ops.sweep(T0 + 5.0 + FIRST_RETRY_SECS);
    assert_eq!(s.fake.close_tries.load(Ordering::SeqCst), 2);
    s.ops.sweep(T0 + 5.0 + FIRST_RETRY_SECS * 2.0);
    assert_eq!(
        s.fake.close_tries.load(Ordering::SeqCst),
        2,
        "the wait doubled"
    );
    *s.fake.close_fails.lock().unwrap() = None;
    s.ops.sweep(T0 + 5.0 + FIRST_RETRY_SECS * 3.0);
    assert_eq!(s.fake.closed(), vec!["new-b".to_string()]);
    assert!(s.jobs().is_empty());
}

#[test]
fn a_lane_that_waits_for_a_session_move_is_tried_again_at_the_same_pace() {
    let s = setup("retry-moving", vec![], &["b"]);
    let job = s.job(json!({}), T0);
    let moving = notchling_locale::accounts::sessions_moving();
    *s.fake.close_fails.lock().unwrap() = Some(moving);
    s.done(&job, T0).unwrap();
    for n in 1..4_u32 {
        s.ops.sweep(T0 + FIRST_RETRY_SECS * f64::from(n));
        assert_eq!(s.fake.close_tries.load(Ordering::SeqCst), n + 1);
    }
    *s.fake.close_fails.lock().unwrap() = Some("the Keychain said no");
    s.ops.sweep(T0 + FIRST_RETRY_SECS * 4.0);
    let next = T0 + FIRST_RETRY_SECS * 5.0;
    assert_eq!(
        s.ops.backoff().get("new-b"),
        Some(&(next, FIRST_RETRY_SECS))
    );
}

#[test]
fn a_lane_the_user_took_over_is_left_alone() {
    let s = setup("moved", vec![], &["b"]);
    let job = s.job(json!({}), T0);
    {
        let mut lanes = s.fake.lanes.lock().unwrap();
        lanes[0].account_id = "c".into();
        lanes[0].temporary = false;
    }
    s.done(&job, T0 + 5.0).unwrap();
    assert!(s.fake.closed().is_empty());
    assert!(s.jobs().is_empty());
}

#[test]
fn a_job_on_the_main_login_is_recorded_without_a_lane() {
    let s = setup("main", vec![], &["a"]);
    let reply = s.account(json!({}), T0);
    assert!(reply["configDir"].is_null());
    assert_eq!(s.jobs()[0].lane, None);
    let file = claude_jobs::path(&s.dir);
    assert!(claude_jobs::main_login_busy(
        &file,
        T0 + 1e6,
        s.pids.as_ref()
    ));
    s.done(reply["job"].as_str().unwrap(), T0 + 5.0).unwrap();
    assert!(!claude_jobs::main_login_busy(
        &file,
        T0 + 6.0,
        s.pids.as_ref()
    ));
}

#[test]
fn only_the_cli_that_got_the_job_may_start_or_finish_it() {
    let s = setup("peer", vec![], &["b"]);
    let job = s.job(json!({}), T0);
    s.pids.run(CHILD, 7, CLI);
    let other = Some(CLI + 1);
    assert!(s
        .ops
        .started(&json!({"job": job, "pid": CHILD}), other)
        .is_err());
    assert!(s.ops.done(&json!({"job": job}), other, T0 + 1.0).is_err());
    assert!(s.ops.done(&json!({"job": job}), None, T0 + 1.0).is_err());
    assert!(s.fake.closed().is_empty());
    assert_eq!(s.jobs()[0].child, None);
}

#[test]
fn a_started_pid_must_be_a_child_of_the_jobs_cli() {
    let s = setup("not-child", vec![], &["b"]);
    let job = s.job(json!({}), T0);
    s.pids.run(CHILD, 7, 999);
    assert!(s.started(&job, CHILD).is_err());
    assert!(s.started(&job, 1).is_err());
    s.pids.run(CHILD, 7, CLI);
    s.started(&job, CHILD).unwrap();
    assert_eq!(
        s.jobs()[0].child,
        Some(Proc {
            pid: CHILD,
            start: Some(7)
        })
    );
}

#[test]
fn done_needs_a_job_the_daemon_issued_and_takes_the_account_from_it() {
    let s = setup("done", vec![], &["b"]);
    assert!(s.done("dj-made-up", T0).is_err());
    assert!(s.ops.done(&json!({"account": "b"}), Some(CLI), T0).is_err());
    let job = s.job(json!({}), T0);
    let args = json!({"job": job, "account": "a", "email": "evil@x.com", "model": "sonnet",
        "tokens": 10, "cost_usd": 0.5});
    let done = s.ops.done(&args, Some(CLI), T0 + 5.0).unwrap();
    assert!(done.notice.unwrap().contains("b@x.com"));
    assert_eq!(done.account, "b");
    assert!(s.ops.done(&args, Some(CLI), T0 + 6.0).is_err());
    let log = claude_log::load(&claude_log::path(&s.dir));
    assert_eq!(log.len(), 1);
    assert_eq!(
        (log[0].account.as_str(), log[0].email.as_str()),
        ("b", "b@x.com")
    );
}

#[test]
fn what_the_job_reports_is_clamped() {
    let s = setup("clamp", vec![lane("b")], &["b"]);
    let job = s.job(json!({}), T0);
    let long = "x".repeat(5000);
    s.ops
        .done(
            &json!({"job": job, "tokens": u64::MAX, "cost_usd": -4.0, "session": long}),
            Some(CLI),
            T0 + 1.0,
        )
        .unwrap();
    let log = claude_log::load(&claude_log::path(&s.dir));
    assert_eq!(log[0].tokens, Some(MAX_TOKENS));
    assert_eq!(log[0].cost_usd, Some(0.0));
    assert_eq!(log[0].session.as_ref().unwrap().len(), MAX_TEXT);
}

#[test]
fn the_first_job_of_an_account_each_local_day_is_noticed() {
    let s = setup("notice", vec![lane("b"), lane("a")], &["a", "b"]);
    let run = |account: &str, at: f64| {
        let job = s.job(json!({"account": account}), at);
        s.done(&job, at + 1.0).unwrap()
    };
    assert!(run("b", T0).notice.is_some());
    assert!(run("b", T0 + 60.0).notice.is_none());
    assert!(run("b", T0 + 86_400.0).notice.is_some());
    assert!(run("a", T0).notice.is_some());
    let log = claude_log::load(&claude_log::path(&s.dir));
    let totals = claude_log::totals(&log, "b");
    assert_eq!(totals.jobs, 3);
}

fn uses(dir: &str, job: Option<&str>) -> Seen {
    Seen {
        pid: 4300,
        config_dir: Some(dir.to_string()),
        job: job.map(String::from),
        ..Seen::default()
    }
}

#[test]
fn a_lane_a_process_still_runs_on_is_not_closed_and_not_held_back() {
    let s = setup("in-use", vec![], &["b"]);
    let job = s.job(json!({}), T0);
    s.pids
        .seen
        .lock()
        .unwrap()
        .push(uses("/lanes/new-b/", None));
    s.done(&job, T0 + 5.0).unwrap();
    s.ops.sweep(T0 + 1e6);
    assert!(s.fake.closed().is_empty());
    assert_eq!(s.fake.close_tries.load(Ordering::SeqCst), 0);
    assert!(s.ops.backoff().is_empty());
    assert_eq!(s.jobs().len(), 1);
    s.pids.seen.lock().unwrap().clear();
    s.ops.sweep(T0 + 1e6 + 1.0);
    assert_eq!(s.fake.closed(), vec!["new-b".to_string()]);
    assert!(s.jobs().is_empty());
}

#[test]
fn a_job_whose_cli_died_unnamed_lives_while_a_process_carries_its_id() {
    let s = setup("marker", vec![], &["b"]);
    let job = s.job(json!({"timeout_secs": 60}), T0);
    s.exits();
    s.pids.seen.lock().unwrap().push(Seen {
        pid: 4300,
        config_dir: None,
        job: Some(job.clone()),
        ..Seen::default()
    });
    s.ops.sweep(T0 + 1e6);
    assert!(s.fake.closed().is_empty());
    s.pids.seen.lock().unwrap().clear();
    s.ops.sweep(T0 + 1e6);
    assert_eq!(s.fake.closed(), vec!["new-b".to_string()]);
}

#[test]
fn the_tick_skips_while_a_job_holds_the_flow() {
    let mut orphan = lane("b");
    orphan.temporary = true;
    let s = setup("busy", vec![lane("a")], &["b"]);
    s.fake.lanes.lock().unwrap().push(orphan);
    {
        let _held = s.ops.flow();
        s.ops.sweep(T0);
        assert!(s.fake.closed().is_empty());
    }
    s.ops.sweep(T0);
    assert_eq!(s.fake.closed(), vec!["lane-b".to_string()]);
}

#[test]
fn a_retry_wait_is_forgotten_once_its_lane_is_gone() {
    let s = setup("prune", vec![], &["b"]);
    let job = s.job(json!({}), T0);
    *s.fake.close_fails.lock().unwrap() = Some("the Keychain said no");
    s.done(&job, T0 + 5.0).unwrap();
    assert!(s.ops.backoff().contains_key("new-b"));
    s.fake.lanes.lock().unwrap().clear();
    s.ops.sweep(T0 + 6.0);
    assert!(s.ops.backoff().is_empty());
}

#[test]
fn a_record_says_opened_while_its_lane_is_temporary() {
    let s = setup("opened-field", vec![lane("a")], &["a", "b"]);
    let temp = s.job(json!({"account": "b"}), T0);
    let kept = s.job(json!({"account": "a"}), T0);
    let jobs = s.jobs();
    let of = |id: &str| jobs.iter().find(|j| j.id == id).unwrap().clone();
    assert!(of(&temp).opened);
    assert!(!of(&kept).opened);
    assert_eq!(of(&temp).format, claude_jobs::FORMAT);
}

fn old_record(id: &str, lane: &str, account: &str) -> Value {
    json!({"id": id, "account": account, "email": format!("{account}@x.com"), "lane": lane,
        "opened": true, "started": T0, "deadline": T0 + 60.0})
}

fn real_lane(s: &Setup, name: &str, account: &str) {
    let mut made = lane(account);
    made.name = name.into();
    made.path = s.dir.join(name).to_string_lossy().to_string();
    std::fs::create_dir_all(&made.path).unwrap();
    s.fake.lanes.lock().unwrap().push(made);
}

#[test]
fn an_old_record_that_opened_its_lane_makes_the_lane_temporary() {
    let s = setup("old-record", vec![lane("a")], &["b"]);
    real_lane(&s, "lane-b", "b");
    real_lane(&s, "lane-late", "b");
    let mut taken = lane("c");
    taken.name = "lane-moved".into();
    taken.path = s.dir.join("lane-b").to_string_lossy().to_string();
    s.fake.lanes.lock().unwrap().push(taken);
    let mut late = old_record("dj-old-4", "lane-late", "b");
    late["started"] = json!(1000.0);
    late["deadline"] = json!(1060.0);
    let records = json!([
        old_record("dj-old-1", "lane-b", "b"),
        old_record("dj-old-2", "lane-moved", "b"),
        old_record("dj-old-3", "lane-gone", "b"),
        late,
    ]);
    std::fs::write(claude_jobs::path(&s.dir), records.to_string()).unwrap();
    s.ops.sweep(T0 + 1.0);
    let temporary: Vec<String> = s
        .fake
        .lanes()
        .into_iter()
        .filter(|l| l.temporary)
        .map(|l| l.name)
        .collect();
    assert_eq!(
        temporary,
        vec!["lane-b".to_string()],
        "lane-late was made long after its record began"
    );
    assert!(s.fake.closed().is_empty(), "the old job may still run");
    assert!(s.jobs().iter().all(|j| j.format == claude_jobs::FORMAT));
    s.ops.sweep(T0 + 61.0 + claude_jobs::MARGIN_SECS);
    assert_eq!(s.fake.closed(), vec!["lane-b".to_string()]);
    assert!(s.fake.lanes().iter().any(|l| l.name == "lane-moved"));
    assert!(s.fake.lanes().iter().any(|l| l.name == "lane-late"));
}

#[test]
fn a_started_pid_without_a_start_time_counts_as_already_gone() {
    let s = setup("no-start", vec![], &["b"]);
    let job = s.job(json!({}), T0);
    s.pids.parents.lock().unwrap().insert(CHILD, CLI);
    s.started(&job, CHILD).unwrap();
    let child = s.jobs()[0].child.unwrap();
    assert_eq!(child.start, Some(ENDED));
    s.pids.run(CHILD, 9, 1);
    assert!(!child.alive(s.pids.as_ref()), "a reused pid is not ours");
}

#[test]
fn a_lane_the_limit_watcher_moved_to_another_account_still_closes_after_its_job() {
    let s = setup("limit-moved", vec![], &["b"]);
    let job = s.job(json!({}), T0);
    s.fake.lanes.lock().unwrap()[0].account_id = "c".into();
    s.ops.sweep(T0 + 1.0);
    assert!(s.fake.closed().is_empty(), "its job still runs");
    s.done(&job, T0 + 5.0).unwrap();
    assert_eq!(s.fake.closed(), vec!["new-b".to_string()]);
    assert!(s.jobs().is_empty());
}

fn kept_events(s: &Setup) -> Vec<notchling_events::Event> {
    s.fake
        .sink
        .events()
        .into_iter()
        .filter(|e| e.spec.name == "lane.changed" && e.outcome == Outcome::Info)
        .collect()
}

#[test]
fn a_lane_kept_for_a_process_says_so_once_an_hour_with_the_pid() {
    let s = setup("kept-event", vec![], &["b"]);
    let job = s.job(json!({}), T0);
    s.pids
        .seen
        .lock()
        .unwrap()
        .push(uses("/lanes/new-b/", None));
    s.done(&job, T0 + 5.0).unwrap();
    assert_eq!(kept_events(&s).len(), 1);
    s.ops.sweep(T0 + 10.0);
    s.ops.sweep(T0 + 3000.0);
    assert_eq!(kept_events(&s).len(), 1);
    s.ops.sweep(T0 + 3606.0);
    assert_eq!(kept_events(&s).len(), 2);
    assert!(s.fake.closed().is_empty());
}

#[test]
fn a_scan_that_could_not_finish_keeps_the_lane_and_says_so() {
    let s = setup("cut-scan", vec![], &["b"]);
    let job = s.job(json!({}), T0);
    s.pids.cut.store(true, Ordering::SeqCst);
    s.done(&job, T0 + 5.0).unwrap();
    s.ops.sweep(T0 + 1e6);
    assert!(s.fake.closed().is_empty());
    assert_eq!(s.fake.close_tries.load(Ordering::SeqCst), 0);
    assert_eq!(kept_events(&s).len(), 2);
    s.pids.cut.store(false, Ordering::SeqCst);
    s.ops.sweep(T0 + 1e6 + 1.0);
    assert_eq!(s.fake.closed(), vec!["new-b".to_string()]);
}

#[test]
fn a_claude_that_hides_its_environment_keeps_the_temporary_lane() {
    let s = setup("blind-claude", vec![], &["b"]);
    let job = s.job(json!({}), T0);
    s.pids.seen.lock().unwrap().push(Seen::unreadable(4400));
    s.done(&job, T0 + 5.0).unwrap();
    s.ops.sweep(T0 + 1e6);
    assert!(s.fake.closed().is_empty());
    assert_eq!(kept_events(&s).len(), 2);
    s.pids.seen.lock().unwrap().clear();
    s.ops.sweep(T0 + 1e6 + 1.0);
    assert_eq!(s.fake.closed(), vec!["new-b".to_string()]);
}

#[test]
fn a_lane_named_by_another_spelling_of_its_folder_is_still_in_use() {
    let s = setup("spelling", vec![], &["b"]);
    let job = s.job(json!({}), T0);
    s.pids.seen.lock().unwrap().push(uses("new-b", None));
    s.done(&job, T0 + 5.0).unwrap();
    s.ops.sweep(T0 + 1e6);
    assert!(s.fake.closed().is_empty());
}

#[path = "claude_ops_agent_tests.rs"]
mod agent;

#[path = "claude_ops_build_tests.rs"]
mod build;

#[path = "claude_ops_room_tests.rs"]
mod room;
