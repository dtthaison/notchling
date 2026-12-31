use crate::acting_ops_tests::FakeRoom;
use crate::cost_ops::CostSetup;
use crate::limits_ops::*;
use crate::switches::{SwitchFlag, ACCOUNTS, ACCOUNTS_OFF};
use notchling_engine::cost::cache::CACHE_DOC;
use notchling_engine::cost::tracker::{Root, CLAUDE_CODE};
use notchling_engine::cost::CostService;
use notchling_engine::limits::mode::{LimitConfig, LimitMode, ANTIGRAVITY, CLAUDE};
use notchling_engine::limits::report::{Bar, BarKind, Group, UsageReport};
use notchling_engine::limits::sources::{
    AccountInfo, ClaudeSource, LaneInfo, ProviderAccountInfo, ProviderSource, StoppedJob,
    StoppedJobs,
};
use notchling_engine::limits::usage::{AccountUsage, UsageWindow};
use notchling_local_api::{ErrorCode, OpSpec};
use serde_json::{json, Value};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

pub(crate) const NOW: f64 = 1_800_000_000.0;

pub struct TempDir(std::path::PathBuf);

impl TempDir {
    pub fn new(tag: &str) -> TempDir {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let n = NEXT.fetch_add(1, Ordering::SeqCst);
        let dir = crate::test_tmp::sweep_at_exit(
            std::env::temp_dir().join(format!("nl-limits-{tag}-{}-{n}", std::process::id())),
        );
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        TempDir(dir)
    }

    pub fn root(&self) -> &std::path::Path {
        &self.0
    }

    pub fn path(&self, rel: &str) -> std::path::PathBuf {
        self.0.join(rel)
    }

    pub fn write(&self, rel: &str, text: &str) {
        let path = self.path(rel);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        crate::inbox_ops::live::settle_under(&self.0);
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

struct Untouchable;

impl ClaudeSource for Untouchable {
    fn sync_usage(&self) {
        panic!("a usage request was made");
    }
    fn accounts(&self) -> Vec<AccountInfo> {
        panic!("accounts were read");
    }
    fn active_id(&self) -> Option<String> {
        panic!("the login was read");
    }
    fn usage(&self, _: &str) -> Option<AccountUsage> {
        panic!("usage was read");
    }
    fn lanes(&self) -> Vec<LaneInfo> {
        panic!("lanes were read");
    }
    fn switch_to(&self, _: &str) -> Result<(), String> {
        panic!("a switch was made");
    }
    fn switch_lane(&self, _: &str, _: &str) -> Result<(), String> {
        panic!("a lane was switched");
    }
}

impl StoppedJobs for Untouchable {
    fn stopped(&self) -> Vec<StoppedJob> {
        panic!("transcripts were scanned");
    }
    fn nudge(&self, _: &str, _: &str) -> bool {
        panic!("a job was nudged");
    }
}

impl ProviderSource for Untouchable {
    fn sync_usage(&self) {
        panic!("a usage request was made");
    }
    fn accounts(&self) -> Vec<ProviderAccountInfo> {
        panic!("accounts were read");
    }
    fn active_id(&self) -> Option<String> {
        panic!("the login was read");
    }
    fn usage_report(&self, _: &str) -> Option<UsageReport> {
        panic!("usage was read");
    }
    fn switch_to(&self, _: &str) -> Result<(), String> {
        panic!("a switch was made");
    }
}

#[derive(Default)]
pub(crate) struct Claude {
    pub(crate) me: Mutex<f64>,
    pub(crate) active: Option<&'static str>,
    pub(crate) active_usage: Option<AccountUsage>,
    syncs: AtomicU32,
    switched: Mutex<Vec<String>>,
}

fn usage(session: f64) -> AccountUsage {
    AccountUsage {
        session: Some(UsageWindow {
            percent: session,
            resets_at: Some(NOW + 3600.0),
        }),
        week: Some(UsageWindow {
            percent: 5.0,
            resets_at: None,
        }),
        fetched: NOW,
        ..AccountUsage::default()
    }
}

impl ClaudeSource for Claude {
    fn sync_usage(&self) {
        self.syncs.fetch_add(1, Ordering::SeqCst);
    }
    fn accounts(&self) -> Vec<AccountInfo> {
        [self.active.unwrap_or("me"), "other"]
            .iter()
            .map(|id| AccountInfo {
                id: id.to_string(),
                email: format!("{id}@x.com"),
                needs_login: false,
            })
            .collect()
    }
    fn active_id(&self) -> Option<String> {
        Some(self.active.unwrap_or("me").into())
    }
    fn usage(&self, id: &str) -> Option<AccountUsage> {
        Some(if id == self.active.unwrap_or("me") {
            self.active_usage
                .clone()
                .unwrap_or_else(|| usage(*self.me.lock().unwrap()))
        } else {
            usage(10.0)
        })
    }
    fn lanes(&self) -> Vec<LaneInfo> {
        Vec::new()
    }
    fn switch_to(&self, id: &str) -> Result<(), String> {
        self.switched.lock().unwrap().push(id.to_string());
        Ok(())
    }
    fn switch_lane(&self, _: &str, _: &str) -> Result<(), String> {
        Ok(())
    }
}

pub(crate) struct NoJobs;

impl StoppedJobs for NoJobs {
    fn stopped(&self) -> Vec<StoppedJob> {
        Vec::new()
    }
    fn nudge(&self, _: &str, _: &str) -> bool {
        false
    }
}

fn ops_with(tmp: &TempDir, flag: Arc<SwitchFlag>, room: Arc<FakeRoom>) -> LimitsOps {
    let cost = CostSetup {
        roots: vec![Root {
            dir: tmp.path("claude/projects"),
            channel: CLAUDE_CODE,
        }],
        cache_data: None,
        account_log: tmp.path("account-log.json"),
        catalog: Arc::new(notchling_engine::catalog::Catalog::built_in()),
    }
    .service();
    LimitsOps::new(flag, Arc::new(LimitConfig::in_memory()), cost, room)
        .with_clock(Arc::new(|| NOW))
}

pub fn rig() -> (TempDir, Arc<SwitchFlag>, Arc<FakeRoom>, LimitsOps) {
    let tmp = TempDir::new("limits-ops");
    let flag = SwitchFlag::off(ACCOUNTS, ACCOUNTS_OFF);
    let room = Arc::new(FakeRoom::default());
    let ops = ops_with(&tmp, flag.clone(), room.clone());
    (tmp, flag, room, ops)
}

#[test]
fn the_switch_is_off_at_every_start() {
    assert!(!SwitchFlag::off(ACCOUNTS, ACCOUNTS_OFF).is_on());
}

#[test]
fn with_accounts_off_no_store_is_ever_touched() {
    let (_tmp, _flag, room, ops) = rig();
    ops.set_claude(Arc::new(Untouchable), Arc::new(Untouchable));
    ops.set_codex(
        Arc::new(Untouchable),
        Box::new(|| panic!("the process list was read")),
    );
    ops.set_antigravity(Arc::new(Untouchable), Box::new(|| true));
    for i in 0..5 {
        assert!(!ops.tick_at(NOW + f64::from(i) * 400.0), "nothing ran");
    }
    let status = ops.call(LIMITS_STATUS, &json!({})).unwrap();
    assert_eq!(status["accounts_on"], json!(false));
    assert_eq!(status["watching"], json!(false));
    ops.call(
        LIMITS_SET_MODE,
        &json!({"provider": "claude", "mode": "notify"}),
    )
    .unwrap();
    assert!(room.events.lock().unwrap().is_empty());
}

#[test]
fn the_loop_thread_does_nothing_while_off_and_works_once_on() {
    let tmp = TempDir::new("limits-loop");
    let flag = SwitchFlag::off(ACCOUNTS, ACCOUNTS_OFF);
    let ops = Arc::new(
        ops_with(&tmp, flag.clone(), Arc::new(FakeRoom::default()))
            .with_tick(Duration::from_millis(10)),
    );
    let claude = Arc::new(Claude::default());
    *claude.me.lock().unwrap() = 50.0;
    ops.set_claude(Arc::new(Untouchable), Arc::new(Untouchable));
    ops.spawn_loop();
    std::thread::sleep(Duration::from_millis(80));
    ops.set_claude(claude.clone(), Arc::new(NoJobs));
    flag.set(true);
    let deadline = Instant::now() + Duration::from_secs(5);
    while claude.syncs.load(Ordering::SeqCst) == 0 {
        assert!(
            Instant::now() < deadline,
            "the loop did not run once accounts was on"
        );
        std::thread::sleep(Duration::from_millis(5));
    }
    flag.set(false);
    ops.close();
    assert_eq!(
        claude.syncs.load(Ordering::SeqCst),
        1,
        "synced once, not every tick"
    );
}

#[test]
fn a_climb_is_said_once_and_sent_as_an_event() {
    let (_tmp, flag, room, ops) = rig();
    let claude = Arc::new(Claude::default());
    *claude.me.lock().unwrap() = 92.0;
    ops.config().set_mode(&CLAUDE, LimitMode::Notify).unwrap();
    ops.set_claude(claude.clone(), Arc::new(NoJobs));
    flag.set(true);
    assert!(ops.tick_at(NOW));
    assert!(ops.tick_at(NOW + 10.0));
    let notices = room.named("limits.notice");
    assert_eq!(notices.len(), 1);
    assert!(notices[0]["text"]
        .as_str()
        .unwrap()
        .contains("at 92% of its 5-hour limit"));
    assert!(
        claude.switched.lock().unwrap().is_empty(),
        "Notify never switches"
    );
    assert_eq!(claude.syncs.load(Ordering::SeqCst), 1);
    ops.tick_at(NOW + 301.0);
    assert_eq!(claude.syncs.load(Ordering::SeqCst), 2);

    let status = ops.call(LIMITS_STATUS, &json!({})).unwrap();
    assert_eq!(status["watching"], json!(true));
    let c = &status["providers"][0];
    assert_eq!(c["id"], json!("claude"));
    assert_eq!(c["registered"], json!(true));
    assert_eq!(c["active"], json!("me@x.com"));
    assert_eq!(c["active_id"], json!("me"));
    assert_eq!(c["windows"][0]["name"], json!("5-hour"));
    assert_eq!(status["notices"].as_array().unwrap().len(), 1);
    assert_eq!(status["providers"][1]["registered"], json!(false));
    assert_eq!(status["providers"][1]["active_id"], Value::Null);
}

#[test]
fn switching_off_the_mode_empties_the_status_numbers_on_the_next_round() {
    let (_tmp, flag, _room, ops) = rig();
    let claude = Arc::new(Claude::default());
    *claude.me.lock().unwrap() = 50.0;
    ops.config().set_mode(&CLAUDE, LimitMode::Notify).unwrap();
    ops.set_claude(claude.clone(), Arc::new(NoJobs));
    flag.set(true);
    ops.tick_at(NOW);
    let status = ops.call(LIMITS_STATUS, &json!({})).unwrap();
    assert_eq!(status["providers"][0]["active_id"], json!("me"));
    assert_eq!(
        status["providers"][0]["windows"].as_array().unwrap().len(),
        2
    );
    ops.config().set_mode(&CLAUDE, LimitMode::Off).unwrap();
    ops.tick_at(NOW + 10.0);
    let status = ops.call(LIMITS_STATUS, &json!({})).unwrap();
    assert_eq!(status["providers"][0]["active_id"], Value::Null);
    assert_eq!(status["providers"][0]["windows"], json!([]));
}

#[test]
fn turning_accounts_off_drops_what_was_seen_and_the_next_round_on_syncs_afresh() {
    let (_tmp, flag, _room, ops) = rig();
    let claude = Arc::new(Claude::default());
    *claude.me.lock().unwrap() = 50.0;
    ops.set_claude(claude.clone(), Arc::new(NoJobs));
    flag.set(true);
    assert!(ops.tick_at(NOW));
    assert_eq!(claude.syncs.load(Ordering::SeqCst), 1);
    let status = ops.call(LIMITS_STATUS, &json!({})).unwrap();
    assert_eq!(status["providers"][0]["active"], json!("me@x.com"));

    flag.set(false);
    let status = ops.call(LIMITS_STATUS, &json!({})).unwrap();
    assert_eq!(status["providers"][0]["active"], Value::Null, "forgotten");
    assert_eq!(status["providers"][0]["windows"], json!([]));
    flag.set(true);
    assert!(ops.tick_at(NOW + 10.0));
    assert_eq!(claude.syncs.load(Ordering::SeqCst), 2);
}

#[test]
fn notify_and_switch_switches_only_through_the_store_and_only_when_on() {
    let (_tmp, flag, _room, ops) = rig();
    let claude = Arc::new(Claude::default());
    *claude.me.lock().unwrap() = 97.0;
    ops.set_claude(claude.clone(), Arc::new(NoJobs));
    assert!(!ops.tick_at(NOW));
    assert!(claude.switched.lock().unwrap().is_empty());
    flag.set(true);
    ops.tick_at(NOW);
    assert_eq!(*claude.switched.lock().unwrap(), ["other"]);
    flag.set(false);
    *claude.me.lock().unwrap() = 99.0;
    ops.tick_at(NOW + 4000.0);
    assert_eq!(
        claude.switched.lock().unwrap().len(),
        1,
        "off again: no more"
    );
}

#[test]
fn set_mode_checks_everything_before_it_writes() {
    let (_tmp, _flag, _room, ops) = rig();
    let set = |args: Value| ops.call(LIMITS_SET_MODE, &args);
    assert_eq!(
        set(json!({"provider": "codex", "mode": "notifyAndSwitch", "switch_at": 90})).unwrap(),
        json!({"provider": "codex", "mode": "notifyAndSwitch", "switch_at": 90})
    );
    for (args, why) in [
        (
            json!({"provider": "claude", "mode": "sometimes"}),
            "unknown mode",
        ),
        (
            json!({"provider": "gemini", "mode": "off"}),
            "unknown provider",
        ),
        (json!({"mode": "off"}), "no provider"),
        (json!({"provider": "claude"}), "nothing to set"),
        (
            json!({"provider": "claude", "switch_at": 79}),
            "below the range",
        ),
        (
            json!({"provider": "claude", "switch_at": 100}),
            "above the range",
        ),
        (
            json!({"provider": "claude", "switch_at": "95"}),
            "not a number",
        ),
        (json!({"provider": "claude", "mode": 1}), "not a string"),
        (
            json!({"provider": "antigravity", "mode": "sometimes", "switch_at": 85}),
            "all or nothing",
        ),
    ] {
        let e = set(args).unwrap_err();
        assert_eq!(e.code, ErrorCode::BadRequest, "{why}");
    }
    let status = ops.call(LIMITS_STATUS, &json!({})).unwrap();
    assert_eq!(
        status["switch_at"],
        json!(90),
        "a refused call changed nothing"
    );
    assert_eq!(status["providers"][2]["mode"], json!("notify"));
    assert_eq!(
        status["providers"][2]["modes"],
        json!(["off", "notify", "notifyAndSwitch"]),
        "Antigravity offers every mode"
    );
    assert_eq!(ops.config().mode(&ANTIGRAVITY), LimitMode::Notify);
    assert_eq!(
        set(json!({"provider": "antigravity", "mode": "notifyAndSwitch"})).unwrap()["mode"],
        json!("notifyAndSwitch")
    );
}

#[test]
fn the_default_modes_are_the_swift_apps() {
    let (_tmp, _flag, _room, ops) = rig();
    let status = ops.call(LIMITS_STATUS, &json!({})).unwrap();
    let modes: Vec<_> = status["providers"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| (p["id"].as_str().unwrap(), p["mode"].as_str().unwrap()))
        .collect();
    assert_eq!(
        modes,
        [
            ("claude", "notifyAndSwitch"),
            ("codex", "notify"),
            ("antigravity", "notify")
        ]
    );
    assert_eq!(status["switch_at"], json!(95));
}

#[test]
fn tiers() {
    let (_tmp, _flag, _room, ops) = rig();
    assert_eq!(ops.spec(LIMITS_STATUS), Some(OpSpec::APP));
    assert_eq!(ops.spec(LIMITS_SET_MODE), Some(OpSpec::APP));
    assert_eq!(ops.spec(COST_SUMMARY), Some(OpSpec::AGENT_READ));
    assert_eq!(ops.spec("limits.switch"), None);
}

#[test]
fn the_codex_watcher_is_notify_by_default() {
    let (_tmp, flag, room, ops) = rig();
    struct Codex(Mutex<f64>, AtomicU32);
    impl ProviderSource for Codex {
        fn sync_usage(&self) {}
        fn accounts(&self) -> Vec<ProviderAccountInfo> {
            ["me", "other"]
                .iter()
                .map(|id| ProviderAccountInfo {
                    id: id.to_string(),
                    email: format!("{id}@x.com"),
                    needs_login: false,
                    switchable: true,
                })
                .collect()
        }
        fn active_id(&self) -> Option<String> {
            Some("me".into())
        }
        fn usage_report(&self, id: &str) -> Option<UsageReport> {
            let percent = if id == "me" {
                *self.0.lock().unwrap()
            } else {
                5.0
            };
            Some(UsageReport {
                groups: vec![Group {
                    name: Some("Codex".into()),
                    bars: vec![Bar {
                        projected: false,
                        label: "5h".into(),
                        kind: BarKind::Session,
                        percent,
                        resets_at: None,
                    }],
                }],
                fetched: NOW,
            })
        }
        fn switch_to(&self, _: &str) -> Result<(), String> {
            self.1.fetch_add(1, Ordering::SeqCst);
            Ok(())
        }
    }
    let codex = Arc::new(Codex(Mutex::new(99.0), AtomicU32::new(0)));
    ops.set_codex(codex.clone(), Box::new(|| true));
    flag.set(true);
    ops.tick_at(NOW);
    assert_eq!(
        codex.1.load(Ordering::SeqCst),
        0,
        "Notify by default: no switch"
    );
    let texts: Vec<_> = room.named("limits.notice");
    assert!(texts[0]["text"]
        .as_str()
        .unwrap()
        .starts_with("Codex: me@x.com"));
    ops.call(
        LIMITS_SET_MODE,
        &json!({"provider": "codex", "mode": "notifyAndSwitch"}),
    )
    .unwrap();
    ops.tick_at(NOW + 1.0);
    assert_eq!(codex.1.load(Ordering::SeqCst), 1);
}

#[test]
fn a_provider_is_followed_up_on_every_tick_while_accounts_are_on() {
    struct Following(AtomicU32);
    impl ProviderSource for Following {
        fn sync_usage(&self) {}
        fn follow_up(&self) {
            self.0.fetch_add(1, Ordering::SeqCst);
        }
        fn accounts(&self) -> Vec<ProviderAccountInfo> {
            Vec::new()
        }
        fn active_id(&self) -> Option<String> {
            None
        }
        fn usage_report(&self, _: &str) -> Option<UsageReport> {
            None
        }
        fn switch_to(&self, _: &str) -> Result<(), String> {
            Ok(())
        }
    }
    let (_tmp, flag, _room, ops) = rig();
    let source = Arc::new(Following(AtomicU32::new(0)));
    ops.set_antigravity(source.clone(), Box::new(|| true));
    ops.tick_at(NOW);
    ops.tick_at(NOW + 10.0);
    ops.tick_at(NOW + 20.0);
    assert_eq!(source.0.load(Ordering::SeqCst), 0);
    flag.set(true);
    ops.tick_at(NOW + 30.0);
    ops.tick_at(NOW + 40.0);
    ops.tick_at(NOW + 50.0);
    assert!(source.0.load(Ordering::SeqCst) >= 2);
}

#[test]
fn a_job_that_died_is_closed_while_accounts_are_off() {
    let (tmp, _flag, _room, ops) = rig();
    let data = tmp.path("delegated");
    std::fs::create_dir_all(&data).unwrap();
    let ops = ops.with_delegate_in(&data);
    ops.set_claude(Arc::new(Claude::default()), Arc::new(NoJobs));
    assert!(!ops.tick_at(NOW));
    let gone = json!({"pid": 4_000_000, "start": 1});
    let job = json!({"id": "dj-died", "account": "a", "email": "a@x.com", "lane": null,
        "started": 1000.0, "deadline": 2000.0, "cli": gone, "child": gone, "format": 2});
    let file = notchling_engine::delegate::claude_jobs::path(&data);
    std::fs::write(file, json!([job]).to_string()).unwrap();
    assert!(!ops.tick_at(NOW + 1.0), "account switching stays off");
    let log = notchling_engine::delegate::claude_log::path(&data);
    let logged = std::fs::read_to_string(log).unwrap();
    let line: serde_json::Value = serde_json::from_str(logged.trim()).unwrap();
    assert_eq!(line["unknown"], true, "{logged}");
}

fn counting_in(tmp: &TempDir) -> Arc<CostService> {
    let project = tmp.path("claude/projects/-w");
    std::fs::create_dir_all(&project).unwrap();
    let line = json!({
        "type": "assistant", "timestamp": "2027-01-10T00:00:00Z", "requestId": "r",
        "message": {"id": "m", "model": "claude-opus-5-5", "usage": {"output_tokens": 1}},
    });
    std::fs::write(project.join("a.jsonl"), format!("{line}\n")).unwrap();
    CostSetup {
        roots: vec![Root {
            dir: tmp.path("claude/projects"),
            channel: CLAUDE_CODE,
        }],
        cache_data: Some(tmp.path("data")),
        account_log: tmp.path("account-log.json"),
        catalog: Arc::new(notchling_engine::catalog::Catalog::built_in()),
    }
    .service()
}

fn ticking(cost: Arc<CostService>) -> LimitsOps {
    LimitsOps::new(
        SwitchFlag::off(ACCOUNTS, ACCOUNTS_OFF),
        Arc::new(LimitConfig::in_memory()),
        cost,
        Arc::new(FakeRoom::default()),
    )
    .with_clock(Arc::new(|| NOW))
}

#[test]
fn a_tick_ten_minutes_after_the_last_summary_lets_the_usage_count_go() {
    let tmp = TempDir::new("limits-cost-release");
    let ops = ticking(counting_in(&tmp));

    ops.cost().refresh(NOW);
    ops.call(COST_SUMMARY, &json!({})).unwrap();
    ops.tick_at(NOW + 599.0);
    assert_eq!(ops.cost().keys_held(), 1);

    ops.tick_at(NOW + 600.0);
    assert_eq!(ops.cost().keys_held(), 0);
}

#[test]
fn a_saved_count_that_cannot_be_read_is_said_once_not_at_every_scan() {
    let tmp = TempDir::new("limits-cost-unread");
    let said = Arc::new(Mutex::new(Vec::<String>::new()));
    let lines = said.clone();
    let ops = ticking(counting_in(&tmp)).with_unpriced_sink(Box::new(move |line| {
        lines.lock().unwrap().push(line.to_string())
    }));
    let count = || {
        let unread = said
            .lock()
            .unwrap()
            .iter()
            .filter(|line| line.contains("usage count"))
            .count();
        unread
    };
    let sql = |statement: String| {
        notchling_engine::store::open(&tmp.path("data"))
            .unwrap()
            .execute_batch(&statement)
            .unwrap();
    };
    let broken = format!("INSERT OR REPLACE INTO docs VALUES ('{CACHE_DOC}', x'ff00')");

    sql(broken.clone());
    ops.tick_at(NOW);
    assert_eq!(count(), 0);
    for scan in [10.0, 30.0] {
        ops.cost().refresh(NOW + scan);
        ops.tick_at(NOW + scan);
    }
    assert_eq!(count(), 1);

    sql(format!("DELETE FROM docs WHERE name = '{CACHE_DOC}'"));
    ops.cost().refresh(NOW + 50.0);
    ops.call(COST_SUMMARY, &json!({})).unwrap();
    ops.tick_at(NOW + 600.0);
    assert_eq!(ops.cost().keys_held(), 0);
    sql(broken);
    ops.cost().refresh(NOW + 700.0);
    ops.tick_at(NOW + 700.0);
    assert_eq!(count(), 2);
}
