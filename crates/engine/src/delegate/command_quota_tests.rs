use super::{delegate, rig, AcpFake, FakeRun, Ran, Rig, MESSAGE};
use crate::delegate::options::Tool;
use crate::delegate::quota::{self, Detected, Source};
use crate::delegate::quota_switch::{AccountQuota, Progress, QuotaSwitch, Report};
use crate::limits::delegate_quota::DelegateQuota;
use crate::limits::mode::{LimitConfig, LimitMode};
use crate::limits::report::{Bar, BarKind, Group, UsageReport};
use crate::limits::sources::{ProviderAccountInfo, ProviderSource};
use crate::limits::{ProviderLimitWatcher, Setup};
use crate::tools::acp::fake::{FakeHandle, Responder};
use serde_json::{json, Value};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::time::{Duration, Instant};

const NOW: u64 = 1_800_000_000;
const LINE: &str = "⚠ Individual quota reached. Please upgrade your subscription… Resets in 4h41m";
const MODEL: &str = "gemini-4-carbon";
const RESET_DELAY: u64 = 4 * 3600 + 41 * 60;
const WAIT: Duration = Duration::from_secs(5);

struct Accounts {
    tool: Tool,
    now: Arc<AtomicU64>,
    active: Mutex<String>,
    switches: Mutex<Vec<String>>,
    rows: Vec<(&'static str, f64)>,
}

impl ProviderSource for Accounts {
    fn sync_usage(&self) {}

    fn accounts(&self) -> Vec<ProviderAccountInfo> {
        self.rows
            .iter()
            .map(|(id, _)| ProviderAccountInfo {
                id: (*id).into(),
                email: format!("{id}@example.invalid"),
                needs_login: false,
                switchable: true,
            })
            .collect()
    }

    fn active_id(&self) -> Option<String> {
        Some(self.active.lock().unwrap().clone())
    }

    fn usage_report(&self, id: &str) -> Option<UsageReport> {
        let percent = self.rows.iter().find(|(name, _)| *name == id)?.1;
        Some(UsageReport {
            fetched: self.now.load(Ordering::SeqCst) as f64,
            groups: vec![Group {
                name: quota::pool_name(self.tool, MODEL).map(str::to_owned),
                bars: vec![Bar {
                    projected: false,
                    label: "5h".into(),
                    kind: BarKind::Session,
                    percent,
                    resets_at: None,
                }],
            }],
        })
    }

    fn switch_to(&self, id: &str) -> Result<(), String> {
        *self.active.lock().unwrap() = id.into();
        self.switches.lock().unwrap().push(id.into());
        Ok(())
    }
}

struct Flow {
    tool: Tool,
    accounts: Arc<Accounts>,
    quota: Arc<DelegateQuota>,
    watcher: Mutex<ProviderLimitWatcher>,
    store: Mutex<Option<crate::accounts::codex::CodexStore>>,
    mode: LimitMode,
    said: Arc<Mutex<Vec<String>>>,
    reported: Mutex<Option<mpsc::Sender<Progress>>>,
    cleared: Mutex<Vec<(Tool, String, String)>>,
    seat_log: Arc<Mutex<Vec<String>>>,
    save_fails: std::sync::atomic::AtomicBool,
}

impl Flow {
    fn new(
        tool: Tool,
        mode: LimitMode,
        rows: Vec<(&'static str, f64)>,
        rig: &mut Rig,
    ) -> Arc<Self> {
        let dir = rig.root.join("quota");
        rig.deps.quota = Some(Source {
            dir: dir.clone(),
            clock: || NOW as f64,
        });
        let quota = Arc::new(DelegateQuota::default());
        let accounts = Arc::new(Accounts {
            tool,
            now: Arc::new(AtomicU64::new(NOW)),
            active: Mutex::new("first".into()),
            switches: Mutex::new(Vec::new()),
            rows,
        });
        let setup = if tool == Tool::Codex {
            Setup::codex()
        } else {
            Setup::antigravity()
        };
        let config = Arc::new(LimitConfig::in_memory());
        config.set_mode(&setup.provider, mode).unwrap();
        let said = Arc::new(Mutex::new(Vec::new()));
        let notices = said.clone();
        let watcher = ProviderLimitWatcher::new(
            accounts.clone(),
            setup,
            config,
            Box::new(|| 95),
            Box::new(move || tool != Tool::Codex),
            Arc::new(move |text| notices.lock().unwrap().push(text.into())),
        )
        .with_delegate_quota(tool, quota.clone(), Some(dir));
        let flow = Arc::new(Self {
            tool,
            accounts,
            quota,
            watcher: Mutex::new(watcher),
            store: Mutex::new(None),
            mode,
            said,
            reported: Mutex::new(None),
            cleared: Mutex::new(Vec::new()),
            seat_log: Arc::new(Mutex::new(Vec::new())),
            save_fails: std::sync::atomic::AtomicBool::new(false),
        });
        rig.deps.quota_switch = Some(flow.clone());
        if tool == Tool::Codex || mode == LimitMode::NotifyAndSwitch {
            rig.deps.pool = Some(flow.clone());
        }
        if tool == Tool::Codex {
            let day = rig.deps.codex_home.join("sessions/2026/12/12");
            std::fs::create_dir_all(&day).unwrap();
            std::fs::write(
                day.join("rollout-2026-12-12T01-02-03-019e-s1.jsonl"),
                b"session",
            )
            .unwrap();
        }
        flow
    }

    fn now(&self) -> f64 {
        self.accounts.now.load(Ordering::SeqCst) as f64
    }

    fn check(&self) {
        self.watcher.lock().unwrap().check(self.now());
    }

    fn record(&self, account: &str, hit: Detected) -> u64 {
        self.quota
            .record(
                self.tool,
                Report {
                    account: account.to_owned(),
                    model: Some(MODEL.into()),
                    hit,
                },
                self.now(),
            )
            .id
    }
}

impl QuotaSwitch for Flow {
    fn current(&self, tool: Tool, _: Instant) -> Option<AccountQuota> {
        (tool == self.tool).then(|| {
            self.quota
                .snapshot(self.accounts.active_id().unwrap(), self.now())
        })
    }

    fn report(&self, tool: Tool, report: Report, deadline: Instant) -> Progress {
        let entry = self.quota.record(tool, report, self.now());
        let id = entry.id;
        if self.mode == LimitMode::NotifyAndSwitch {
            use crate::delegate::pool::{seat_progress, Pool};
            let rows = self.accounts(tool, deadline);
            self.quota.finish(
                id,
                seat_progress(
                    tool,
                    &rows,
                    entry.requested_model.as_deref().unwrap_or_default(),
                    self.now(),
                ),
            );
        }
        self.check();
        let progress = || self.quota.status(id, self.now());
        if let Some(sender) = self.reported.lock().unwrap().take() {
            sender.send(progress()).unwrap();
        }
        progress()
    }

    fn agy_home(
        &self,
        account: &str,
        _: &crate::delegate::options::Options,
        deps: &mut crate::delegate::deps::Deps,
    ) -> Result<crate::delegate::quota_switch::AgyFinish, String> {
        let dir = deps
            .quota
            .as_ref()
            .unwrap()
            .dir
            .join("agy-delegates")
            .join(account)
            .join("home");
        std::fs::create_dir_all(&dir).unwrap();
        deps.agy_home = Some(dir);
        let log = self.seat_log.clone();
        let seat = account.to_owned();
        deps.agy_reading = Some(Arc::new(move |left| {
            assert!(!left.is_zero());
            log.lock().unwrap().push(format!("read:{seat}"));
        }));
        let log = self.seat_log.clone();
        let seat = account.to_owned();
        let saved = !self.save_fails.load(Ordering::SeqCst);
        Ok(Box::new(move |_, _| {
            log.lock().unwrap().push(format!("finish:{seat}"));
            saved
        }))
    }

    fn codex_home(&self, account: &str, finish: bool, nonce: &str, _: Instant) -> bool {
        let store = self.store.lock().unwrap();
        let Some(store) = &*store else { return true };
        assert_eq!(account, "second");
        let action = if finish { "finish" } else { "prepare" };
        store
            .delegate_request("other:ws", account, action, nonce)
            .is_some()
    }

    fn cleared(&self, tool: Tool, account: &str, model: &str, _: Instant) {
        self.cleared
            .lock()
            .unwrap()
            .push((tool, account.to_owned(), model.to_owned()));
        self.quota.clear(account, tool, model, self.now());
    }

    fn unmoved(&self, tool: Tool, account: &str, model: &str, _: Instant) {
        self.quota.unmoved(account, tool, model, self.now());
        self.check();
    }
}

fn agy_responder(reply_text: impl Fn() -> String + Send + Sync + 'static) -> Responder {
    Arc::new(move |message: &Value, handle: &FakeHandle| {
        let id = &message["id"];
        let reply =
            |result: Value| handle.push(&json!({"jsonrpc": "2.0", "id": id, "result": result}));
        match message["method"].as_str() {
            Some("initialize" | "session/set_config_option") => reply(json!({})),
            Some("session/new" | "session/load") => {
                reply(json!({"sessionId": "fake", "configOptions": [
                    {"id": "model", "name": "Model", "type": "select", "currentValue": MODEL,
                     "options": [{"value": MODEL, "name": "Carbon"}]}
                ]}))
            }
            Some("session/prompt") => {
                handle.push(&json!({"jsonrpc": "2.0", "method": "session/update", "params": {
                    "update": {"sessionUpdate": "agent_message_chunk", "content": {"text": reply_text()}}
                }}));
                reply(json!({"stopReason": "end_turn"}));
            }
            _ => {}
        }
    })
}

fn agy(rig: &Rig) -> Ran {
    delegate(
        rig,
        &[
            "agy",
            "--model",
            MODEL,
            "--timeout",
            "8",
            "--json",
            "--",
            "review",
        ],
        None,
    )
}

fn agy_rig() -> Rig {
    let calls = AtomicU64::new(0);
    let responder = agy_responder(move || {
        if calls.fetch_add(1, Ordering::SeqCst) == 0 {
            LINE.into()
        } else {
            "Looks fine.".into()
        }
    });
    rig(AcpFake::with_responder(responder))
}

#[test]
fn agy_retries_once_in_a_private_home() {
    let mut rig = agy_rig();
    let flow = Flow::new(
        Tool::Agy,
        LimitMode::NotifyAndSwitch,
        vec![("first", 61.0), ("second", 7.0)],
        &mut rig,
    );
    let ran = agy(&rig);
    assert_eq!(ran.code, 0, "{}", ran.out);
    let out: Value = serde_json::from_str(&ran.out).unwrap();
    assert_eq!(out["retriedOn"], "second");
    assert_eq!(out["reply"], "Looks fine.");
    assert_eq!(rig.agy.spawned().len(), 2);
    flow.check();
    assert!(flow.accounts.switches.lock().unwrap().is_empty());
    assert!(flow.said.lock().unwrap().is_empty());
}

#[test]
fn agy_retry_loads_the_same_conversation_with_a_continue_prompt() {
    let mut rig = agy_rig();
    let flow = Flow::new(
        Tool::Agy,
        LimitMode::NotifyAndSwitch,
        vec![("first", 61.0), ("second", 7.0)],
        &mut rig,
    );
    let ran = agy(&rig);
    assert_eq!(ran.code, 0, "{}", ran.out);
    let out: Value = serde_json::from_str(&ran.out).unwrap();
    assert_eq!(out["retriedOn"], "second");
    assert_eq!(out["resumed"], true);
    let spawned = rig.agy.spawned();
    assert_eq!(spawned.len(), 2);
    assert!(spawned[0].requests("session/load").is_empty());
    let loads = spawned[1].requests("session/load");
    assert_eq!(loads.len(), 1);
    assert_eq!(loads[0]["params"]["sessionId"], "fake");
    assert!(spawned[1].requests("session/new").is_empty());
    let prompt = spawned[1].requests("session/prompt");
    let text = prompt[0]["params"]["prompt"][0]["text"].as_str().unwrap();
    assert!(text.contains("Continue the same task"), "{text}");
    assert!(!text.contains("review"), "{text}");
    flow.check();
}

#[test]
fn agy_restarts_with_a_handoff_when_the_conversation_cannot_be_loaded() {
    let calls = AtomicU64::new(0);
    let inner = agy_responder(move || {
        if calls.fetch_add(1, Ordering::SeqCst) == 0 {
            LINE.into()
        } else {
            "Looks fine.".into()
        }
    });
    let responder: Responder = Arc::new(move |message: &Value, handle: &FakeHandle| {
        if message["method"] == "session/load" {
            handle.push(&json!({"jsonrpc": "2.0", "id": message["id"], "error": {
                "code": -32602, "message": "no such conversation"
            }}));
        } else {
            inner(message, handle);
        }
    });
    let mut rig = rig(AcpFake::with_responder(responder));
    let flow = Flow::new(
        Tool::Agy,
        LimitMode::NotifyAndSwitch,
        vec![("first", 61.0), ("second", 7.0)],
        &mut rig,
    );
    let ran = agy(&rig);
    assert_eq!(ran.code, 0, "{}", ran.out);
    let out: Value = serde_json::from_str(&ran.out).unwrap();
    assert_eq!(out["retriedOn"], "second");
    assert_eq!(out["reply"], "Looks fine.");
    assert!(out.get("resumed").is_none(), "{out}");
    let spawned = rig.agy.spawned();
    assert_eq!(spawned.len(), 3);
    let prompt = spawned[2].requests("session/prompt");
    let text = prompt[0]["params"]["prompt"][0]["text"].as_str().unwrap();
    assert!(text.contains("review"), "{text}");
    assert!(text.contains("git status"), "{text}");
    assert!(flow.accounts.switches.lock().unwrap().is_empty());
}

#[test]
fn codex_retry_resumes_the_same_thread_with_a_continue_prompt() {
    let mut rig = rig(AcpFake::new());
    let flow = Flow::new(
        Tool::Codex,
        LimitMode::NotifyAndSwitch,
        vec![("first", 61.0), ("second", 8.0)],
        &mut rig,
    );
    rig.codex.push(
        FakeRun::ok(&[super::STARTED])
            .stderr("Out of credits")
            .exiting(1),
    );
    rig.codex.push(FakeRun::ok(&[MESSAGE]));
    let ran = delegate(&rig, &["codex", "--json", "--", "review"], None);
    assert_eq!(ran.code, 0, "{}", ran.out);
    let out: Value = serde_json::from_str(&ran.out).unwrap();
    assert_eq!(out["retriedOn"], "second");
    assert_eq!(out["resumed"], true);
    let specs = rig.codex.specs();
    assert_eq!(specs.len(), 2);
    assert!(!specs[0].args.iter().any(|a| a == "resume"));
    let resumed = &specs[1].args;
    assert!(resumed.iter().any(|a| a == "resume"), "{resumed:?}");
    assert!(resumed.iter().any(|a| a == "019e-s1"), "{resumed:?}");
    assert!(resumed.last().unwrap().contains("Continue the same task"));
    flow.check();
}

#[test]
fn codex_restarts_with_a_handoff_when_the_resume_fails() {
    let mut rig = rig(AcpFake::new());
    let flow = Flow::new(
        Tool::Codex,
        LimitMode::NotifyAndSwitch,
        vec![("first", 61.0), ("second", 8.0)],
        &mut rig,
    );
    rig.codex.push(
        FakeRun::ok(&[super::STARTED])
            .stderr("Out of credits")
            .exiting(1),
    );
    rig.codex
        .push(FakeRun::ok(&[]).stderr("no rollout found").exiting(1));
    rig.codex.push(FakeRun::ok(&[MESSAGE]));
    let ran = delegate(&rig, &["codex", "--json", "--", "review"], None);
    assert_eq!(ran.code, 0, "{}", ran.out);
    let out: Value = serde_json::from_str(&ran.out).unwrap();
    assert_eq!(out["retriedOn"], "second");
    assert!(out.get("resumed").is_none(), "{out}");
    let specs = rig.codex.specs();
    assert_eq!(specs.len(), 3);
    assert!(!specs[2].args.iter().any(|a| a == "resume"));
    let last = specs[2].args.last().unwrap();
    assert!(
        last.contains("review") && last.contains("git status"),
        "{last}"
    );
    flow.check();
}

#[test]
fn a_resumed_run_that_hits_a_limit_again_does_not_restart() {
    let mut rig = rig(AcpFake::new());
    let flow = Flow::new(
        Tool::Codex,
        LimitMode::NotifyAndSwitch,
        vec![("first", 61.0), ("second", 8.0)],
        &mut rig,
    );
    rig.codex.push(
        FakeRun::ok(&[super::STARTED])
            .stderr("Out of credits")
            .exiting(1),
    );
    rig.codex
        .push(FakeRun::ok(&[]).stderr("Out of credits").exiting(1));
    let ran = delegate(&rig, &["codex", "--json", "--", "review"], None);
    assert_eq!(ran.code, 1, "{}", ran.out);
    assert_eq!(rig.codex.specs().len(), 2);
    flow.check();
}

#[test]
fn notify_reports_the_hit_without_switching_or_retrying() {
    let mut rig = agy_rig();
    let flow = Flow::new(
        Tool::Agy,
        LimitMode::Notify,
        vec![("first", 61.0), ("second", 7.0)],
        &mut rig,
    );
    let ran = agy(&rig);
    assert_eq!(ran.code, 1);
    assert!(
        ran.out
            .contains("individual quota used up, resets in 4h 41m"),
        "{}",
        ran.out
    );
    assert_eq!(rig.agy.spawned().len(), 1);
    assert!(flow.accounts.switches.lock().unwrap().is_empty());
    flow.check();
    assert_eq!(flow.said.lock().unwrap().len(), 1);
}

#[test]
fn agy_resumes_while_the_other_job_is_still_running() {
    let mut hitting = agy_rig();
    let flow = Flow::new(
        Tool::Agy,
        LimitMode::NotifyAndSwitch,
        vec![("first", 61.0), ("second", 7.0)],
        &mut hitting,
    );
    let (started_tx, started_rx) = mpsc::channel();
    let (release_tx, release_rx) = mpsc::channel();
    let release = Mutex::new(release_rx);
    let other_runner = agy_responder(move || {
        started_tx.send(()).unwrap();
        release.lock().unwrap().recv_timeout(WAIT).unwrap();
        "Looks fine.".into()
    });
    let mut other = rig(AcpFake::with_responder(other_runner));
    other.deps.quota = hitting.deps.quota.clone();
    other.deps.quota_switch = Some(flow.clone());
    let (reported_tx, reported_rx) = mpsc::channel();
    *flow.reported.lock().unwrap() = Some(reported_tx);
    std::thread::scope(|thread| {
        let busy = thread.spawn(|| agy(&other));
        started_rx.recv_timeout(WAIT).unwrap();
        let job = thread.spawn(|| agy(&hitting));
        assert_eq!(
            reported_rx.recv_timeout(WAIT).unwrap(),
            Progress::Switched {
                account: "second".into()
            }
        );
        let ran = job.join().unwrap();
        assert_eq!(ran.code, 0, "{}", ran.out);
        let out: Value = serde_json::from_str(&ran.out).unwrap();
        assert_eq!(out["attemptAccounts"], json!(["first", "second"]));
        assert_eq!(out["resumed"], true);
        assert!(hitting.agy.envs()[1]
            .iter()
            .any(|(k, v)| k == "HOME" && v.ends_with("second/home")));
        assert!(flow.accounts.switches.lock().unwrap().is_empty());
        release_tx.send(()).unwrap();
        assert_eq!(busy.join().unwrap().code, 0);
        flow.accounts.now.fetch_add(10, Ordering::SeqCst);
        flow.check();
    });
    flow.check();
    assert!(flow.accounts.switches.lock().unwrap().is_empty());
    assert_eq!(hitting.agy.spawned().len(), 2);
}

#[test]
fn an_individual_hit_excludes_the_account_for_only_that_model_until_reset() {
    let mut rig = agy_rig();
    let flow = Flow::new(
        Tool::Agy,
        LimitMode::NotifyAndSwitch,
        vec![("first", 3.0), ("second", 12.0), ("third", 8.0)],
        &mut rig,
    );
    let hit = quota::detect(LINE).unwrap();
    use crate::delegate::pool::{seat_progress, Pool};
    let pick = |id: &str| {
        assert_eq!(
            seat_progress(
                Tool::Agy,
                &flow.accounts(Tool::Agy, Instant::now() + WAIT),
                MODEL,
                flow.now()
            ),
            Progress::Switched { account: id.into() }
        )
    };
    let first = flow.record("first", hit.clone());
    pick("third");
    let prior = flow.quota.snapshot("first".into(), flow.now());
    assert!(prior.blocked(Tool::Agy, MODEL, flow.now()).is_some());
    assert!(prior
        .blocked(Tool::Agy, "gemini-4-hydrogen", flow.now())
        .is_none());
    assert_eq!(flow.record("first", hit.clone()), first);
    flow.record("third", hit.clone());
    pick("second");
    flow.accounts.now.fetch_add(RESET_DELAY, Ordering::SeqCst);
    flow.record("second", hit);
    pick("first");
}

#[test]
fn codex_credits_failure_retries_without_switching() {
    let mut rig = rig(AcpFake::new());
    let flow = Flow::new(
        Tool::Codex,
        LimitMode::NotifyAndSwitch,
        vec![("first", 61.0), ("second", 8.0)],
        &mut rig,
    );
    rig.codex
        .push(FakeRun::ok(&[]).stderr("Out of credits").exiting(1));
    rig.codex.push(FakeRun::ok(&[MESSAGE]));
    let ran = delegate(&rig, &["codex", "--", "review"], None);
    assert_eq!(ran.code, 0, "{}", ran.out);
    assert!(ran.out.contains("Retried once on account second"));
    assert!(flow.accounts.switches.lock().unwrap().is_empty());
    assert_eq!(rig.codex.specs().len(), 2);
}

#[test]
fn no_room_reports_the_accounts_already_tried() {
    let mut rig = agy_rig();
    let flow = Flow::new(
        Tool::Agy,
        LimitMode::NotifyAndSwitch,
        vec![("first", 61.0), ("second", 10.0)],
        &mut rig,
    );
    flow.record("second", quota::detect(LINE).unwrap());
    let ran = agy(&rig);
    assert_eq!(ran.code, 1, "{}", ran.out);
    let out: Value = serde_json::from_str(&ran.out).unwrap();
    let mut tried = vec!["first", "second"];
    tried.sort();
    assert_eq!(out["triedAccounts"], json!(tried));
    assert!(out["error"]
        .as_str()
        .unwrap()
        .contains("individual quota used up"));
    assert_eq!(rig.agy.spawned().len(), 1);
    assert!(flow.accounts.switches.lock().unwrap().is_empty());
    flow.check();
    let said = flow.said.lock().unwrap().clone();
    assert_eq!(
        said.iter().filter(|s| s.contains("first@")).count(),
        1,
        "{said:?}"
    );
}

#[test]
fn a_busy_private_seat_sends_the_run_to_the_next_seat_at_once() {
    let mut rig = agy_rig();
    let _flow = Flow::new(
        Tool::Agy,
        LimitMode::NotifyAndSwitch,
        vec![("first", 61.0), ("second", 7.0), ("third", 8.0)],
        &mut rig,
    );
    let _gate = crate::delegate::quota_switch::try_gate(
        &rig.deps
            .quota
            .as_ref()
            .unwrap()
            .dir
            .join("agy-delegates/second"),
        Tool::Agy,
        true,
    )
    .unwrap();
    let started = Instant::now();
    let ran = agy(&rig);
    assert_eq!(ran.code, 0, "{}", ran.out);
    let out: Value = serde_json::from_str(&ran.out).unwrap();
    assert_eq!(out["retriedOn"], "third");
    assert!(started.elapsed() < std::time::Duration::from_secs(4));
}

#[test]
fn a_locked_private_agy_login_uses_only_the_time_remaining_in_the_job() {
    let mut rig = agy_rig();
    let flow = Flow::new(
        Tool::Agy,
        LimitMode::NotifyAndSwitch,
        vec![("first", 61.0), ("second", 7.0)],
        &mut rig,
    );
    let gate = crate::delegate::quota_switch::try_gate(
        &rig.deps
            .quota
            .as_ref()
            .unwrap()
            .dir
            .join("agy-delegates/second"),
        Tool::Agy,
        true,
    )
    .unwrap();
    let ran = delegate(
        &rig,
        &["agy", "--timeout", "0.5", "--json", "--", "review"],
        None,
    );
    assert_eq!(ran.code, 124, "{}", ran.out);
    assert_eq!(rig.agy.spawned().len(), 1);
    assert!(flow.accounts.switches.lock().unwrap().is_empty());
    drop(gate);
    flow.check();
    assert!(flow.accounts.switches.lock().unwrap().is_empty());
    let said = flow.said.lock().unwrap().clone();
    assert_eq!(said.len(), 1, "{said:?}");
    assert!(said[0].contains("first@"), "{said:?}");
}

#[test]
fn delegate_models_uses_the_active_accounts_model_hits() {
    let mut rig = agy_rig();
    let flow = Flow::new(
        Tool::Agy,
        LimitMode::Notify,
        vec![("first", 61.0), ("second", 7.0)],
        &mut rig,
    );
    rig.deps.capture = Arc::new(|_, _| {
        Some("gemini-4-hydrogen-high\tHydrogen\ngemini-4-argon-high\tArgon\n".into())
    });
    flow.quota.record(
        Tool::Agy,
        Report {
            account: "first".into(),
            model: Some("gemini-4-hydrogen".into()),
            hit: quota::detect(LINE).unwrap(),
        },
        flow.now(),
    );
    std::fs::write(
        rig.deps.catalog_file.clone().unwrap(),
        r#"{"antigravity":{"picks":[
          {"model":"gemini-4-hydrogen","effort":"high","roles":["review"]},
          {"model":"gemini-4-argon","effort":"high","roles":["review"]}]}}"#,
    )
    .unwrap();
    let args = vec!["--for".into(), "review".into()];
    let mut out = Vec::new();
    let code = super::models_listing(&args, &rig.deps, &mut out);
    let text = String::from_utf8(out).unwrap();
    assert_eq!(code, 0, "{text}");
    assert!(text.starts_with("agy --model gemini-4-argon"), "{text}");
    assert!(
        text.contains("gemini-4-hydrogen: individual quota used up"),
        "{text}"
    );
}

fn ok_agy_rig() -> Rig {
    rig(AcpFake::with_responder(agy_responder(|| {
        "Looks fine.".into()
    })))
}

fn save_room_reading(rig: &Rig, fetched: f64) {
    quota::save(
        &rig.deps.quota.as_ref().unwrap().dir,
        "antigravity",
        &quota::Quota {
            fetched,
            signed_in: true,
            reached: None,
            pools: vec![quota::Pool {
                name: "Gemini Models".into(),
                windows: vec![quota::Window {
                    label: "5h".into(),
                    percent: 11.0,
                    resets_at: None,
                    projected: false,
                }],
            }],
        },
    );
}

struct LegacyAccount(AccountQuota);

impl QuotaSwitch for LegacyAccount {
    fn current(&self, _: Tool, _: Instant) -> Option<AccountQuota> {
        Some(self.0.clone())
    }

    fn report(&self, _: Tool, _: Report, _: Instant) -> Progress {
        Progress::Ignored
    }
}

#[test]
fn fresh_room_reading_after_stored_hit_allows_run() {
    let mut rig = ok_agy_rig();
    let flow = Flow::new(
        Tool::Agy,
        LimitMode::Notify,
        vec![("first", 11.0)],
        &mut rig,
    );
    flow.accounts.now.store(NOW - 300, Ordering::SeqCst);
    flow.record("first", quota::detect(LINE).unwrap());
    save_room_reading(&rig, (NOW - 60) as f64);
    flow.accounts.now.store(NOW, Ordering::SeqCst);
    let ran = agy(&rig);
    assert_eq!(ran.code, 0, "{}", ran.out);
    let out: Value = serde_json::from_str(&ran.out).unwrap();
    assert_eq!(out["reply"], "Looks fine.");
    assert_eq!(rig.agy.spawned().len(), 1);
}

#[test]
fn room_reading_fetched_before_stored_hit_still_refuses() {
    let mut rig = ok_agy_rig();
    let flow = Flow::new(
        Tool::Agy,
        LimitMode::Notify,
        vec![("first", 11.0)],
        &mut rig,
    );
    save_room_reading(&rig, (NOW - 300) as f64);
    flow.accounts.now.store(NOW - 60, Ordering::SeqCst);
    flow.record("first", quota::detect(LINE).unwrap());
    flow.accounts.now.store(NOW, Ordering::SeqCst);
    assert_eq!(
        rig.deps
            .quota
            .as_ref()
            .unwrap()
            .load(Tool::Agy)
            .unwrap()
            .fetched,
        (NOW - 300) as f64
    );
    let ran = agy(&rig);
    assert_eq!(ran.code, 1, "{}", ran.out);
    assert!(ran.out.contains("individual quota used up"), "{}", ran.out);
    assert!(rig.agy.spawned().is_empty());
}

#[test]
fn room_reading_older_than_fifteen_minutes_does_not_override_stored_hit() {
    let mut rig = ok_agy_rig();
    let flow = Flow::new(
        Tool::Agy,
        LimitMode::Notify,
        vec![("first", 11.0)],
        &mut rig,
    );
    flow.accounts.now.store(NOW - 1800, Ordering::SeqCst);
    flow.record("first", quota::detect(LINE).unwrap());
    save_room_reading(&rig, (NOW - 960) as f64);
    flow.accounts.now.store(NOW, Ordering::SeqCst);
    assert_eq!(
        rig.deps
            .quota
            .as_ref()
            .unwrap()
            .load(Tool::Agy)
            .unwrap()
            .fetched,
        (NOW - 960) as f64
    );
    let ran = agy(&rig);
    assert_eq!(ran.code, 1, "{}", ran.out);
    assert!(ran.out.contains("individual quota used up"), "{}", ran.out);
    assert!(rig.agy.spawned().is_empty());
}

#[test]
fn stored_hit_without_recorded_at_is_overridden_by_fresh_room_reading() {
    let mut rig = ok_agy_rig();
    let _flow = Flow::new(
        Tool::Agy,
        LimitMode::Notify,
        vec![("first", 11.0)],
        &mut rig,
    );
    save_room_reading(&rig, (NOW - 60) as f64);
    let legacy: AccountQuota = serde_json::from_value(json!({
        "account": "first",
        "hits": [{
            "model": MODEL,
            "out": {
                "pool": "Gemini Models",
                "what": "individual quota used up",
                "resets_at": (NOW + RESET_DELAY) as f64
            },
            "expiresAt": (NOW + RESET_DELAY) as f64
        }]
    }))
    .unwrap();
    assert_eq!(legacy.hits[0].recorded_at, None);
    assert!(legacy.blocked(Tool::Agy, MODEL, NOW as f64).is_some());
    rig.deps.quota_switch = Some(Arc::new(LegacyAccount(legacy)));
    let ran = agy(&rig);
    assert_eq!(ran.code, 0, "{}", ran.out);
    let out: Value = serde_json::from_str(&ran.out).unwrap();
    assert_eq!(out["reply"], "Looks fine.");
    assert_eq!(rig.agy.spawned().len(), 1);
}

#[test]
fn success_with_applying_hit_calls_cleared_once() {
    let mut rig = ok_agy_rig();
    let flow = Flow::new(
        Tool::Agy,
        LimitMode::Notify,
        vec![("first", 11.0)],
        &mut rig,
    );
    flow.accounts.now.store(NOW - 300, Ordering::SeqCst);
    flow.record("first", quota::detect(LINE).unwrap());
    save_room_reading(&rig, (NOW - 60) as f64);
    flow.accounts.now.store(NOW, Ordering::SeqCst);
    let ran = agy(&rig);
    assert_eq!(ran.code, 0, "{}", ran.out);
    assert_eq!(
        *flow.cleared.lock().unwrap(),
        vec![(Tool::Agy, "first".into(), MODEL.into())]
    );
    assert!(flow.quota.hits(flow.now()).is_empty());
}

#[test]
fn failed_run_does_not_call_cleared() {
    let responder: Responder = Arc::new(|message: &Value, handle: &FakeHandle| {
        let id = &message["id"];
        match message["method"].as_str() {
            Some("initialize" | "session/set_config_option") => {
                handle.push(&json!({"jsonrpc": "2.0", "id": id, "result": {}}));
            }
            Some("session/new") => {
                handle.push(&json!({"jsonrpc": "2.0", "id": id, "result": {
                    "sessionId": "fake",
                    "configOptions": [{
                        "id": "model",
                        "name": "Model",
                        "type": "select",
                        "currentValue": MODEL,
                        "options": [{"value": MODEL, "name": "Carbon"}]
                    }]
                }}));
            }
            Some("session/prompt") => {
                handle.push(&json!({
                    "jsonrpc": "2.0",
                    "id": id,
                    "error": {"code": -32000, "message": "server failure"}
                }));
            }
            _ => {}
        }
    });
    let mut rig = rig(AcpFake::with_responder(responder));
    let flow = Flow::new(
        Tool::Agy,
        LimitMode::Notify,
        vec![("first", 11.0)],
        &mut rig,
    );
    flow.accounts.now.store(NOW - 300, Ordering::SeqCst);
    flow.record("first", quota::detect(LINE).unwrap());
    save_room_reading(&rig, (NOW - 60) as f64);
    flow.accounts.now.store(NOW, Ordering::SeqCst);
    let ran = agy(&rig);
    assert_eq!(ran.code, 1, "{}", ran.out);
    assert_eq!(rig.agy.spawned().len(), 1);
    assert!(flow.cleared.lock().unwrap().is_empty());
    assert_eq!(flow.quota.hits(flow.now()).len(), 1);
}

#[test]
fn success_with_no_applying_hit_does_not_call_cleared() {
    let mut rig = ok_agy_rig();
    let flow = Flow::new(
        Tool::Agy,
        LimitMode::Notify,
        vec![("first", 11.0)],
        &mut rig,
    );
    flow.quota.record(
        Tool::Agy,
        Report {
            account: "first".into(),
            model: Some("gemini-4-hydrogen".into()),
            hit: quota::detect(LINE).unwrap(),
        },
        flow.now(),
    );
    let ran = agy(&rig);
    assert_eq!(ran.code, 0, "{}", ran.out);
    assert!(flow.cleared.lock().unwrap().is_empty());
    assert_eq!(flow.quota.hits(flow.now()).len(), 1);
}

#[path = "command_codex_home_tests.rs"]
mod codex_home;

#[path = "command_agy_home_tests.rs"]
mod agy_home;
