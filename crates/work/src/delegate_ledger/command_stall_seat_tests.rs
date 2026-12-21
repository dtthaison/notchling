use super::*;

struct Seats {
    dir: std::path::PathBuf,
}

impl QuotaSwitch for Seats {
    fn current(&self, _: Tool, _: Instant) -> Option<AccountQuota> {
        Some(AccountQuota {
            account: "first".into(),
            hits: Vec::new(),
        })
    }

    fn report(&self, _: Tool, _: Report, _: Instant) -> Progress {
        Progress::Ignored
    }

    fn agy_home(&self, account: &str, _: &Options, deps: &mut Deps) -> Result<AgyFinish, String> {
        let home = self.dir.join("agy-delegates").join(account).join("home");
        std::fs::create_dir_all(&home).unwrap();
        deps.agy_home = Some(home);
        Ok(Box::new(|_, _| true))
    }
}

impl Pool for Seats {
    fn accounts(&self, _: Tool, _: Instant) -> Vec<PoolAccount> {
        ["first", "second"]
            .iter()
            .map(|id| PoolAccount {
                id: (*id).into(),
                label: (*id).into(),
                active: *id == "first",
                reachable: true,
                ..PoolAccount::default()
            })
            .collect()
    }
}

#[derive(Default)]
struct Seen {
    gate_dir: Mutex<Option<std::path::PathBuf>>,
    first: Mutex<Option<FakeHandle>>,
    first_killed_before_retry: AtomicBool,
    gate_held_by_retry: AtomicBool,
}

fn quiet_once(clock: Arc<FakeClock>) -> AcpFake {
    quiet_once_seen(clock, Arc::new(Seen::default()))
}

fn quiet_once_seen(clock: Arc<FakeClock>, seen: Arc<Seen>) -> AcpFake {
    let prompts = Arc::new(AtomicUsize::new(0));
    AcpFake::with_responder(Arc::new(move |message: &Value, handle: &FakeHandle| {
        if message["method"] == "initialize" {
            let mut first = seen.first.lock().unwrap();
            if first.is_none() {
                *first = Some(handle.clone());
            } else {
                let killed = first.as_ref().is_some_and(FakeHandle::killed);
                seen.first_killed_before_retry
                    .store(killed, Ordering::SeqCst);
            }
        }
        if message["method"] == "session/prompt" && prompts.load(Ordering::SeqCst) > 0 {
            if let Some(dir) = seen.gate_dir.lock().unwrap().as_ref() {
                let blocked = matches!(
                    try_gate(dir, Tool::Agy, true),
                    Err(TryLockError::WouldBlock)
                );
                seen.gate_held_by_retry.store(blocked, Ordering::SeqCst);
            }
        }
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
                if prompts.fetch_add(1, Ordering::SeqCst) == 0 {
                    clock.advance(MINUTE * 21);
                    return;
                }
                handle.push(&json!({"jsonrpc": "2.0", "method": "session/update", "params": {
                    "update": {"sessionUpdate": "agent_message_chunk", "content": {"text": "Looks fine."}}
                }}));
                reply(json!({"stopReason": "end_turn"}));
            }
            _ => {}
        }
    }))
}

#[cfg(any(target_os = "macos", target_os = "linux"))]
#[test]
fn a_stalled_job_runs_once_more_on_another_account_and_names_both() {
    crate::install_test_words();
    let clock = clock();
    let seen = Arc::new(Seen::default());
    let mut rig = rig(quiet_once_seen(clock.clone(), seen.clone()));
    let dir = rig.root.join("quota");
    *seen.gate_dir.lock().unwrap() = Some(dir.clone());
    let seats = Arc::new(Seats { dir: dir.clone() });
    rig.deps.quota = Some(Source {
        dir,
        clock: || 1_800_000_000.0,
    });
    rig.deps.quota_switch = Some(seats.clone());
    rig.deps.pool = Some(seats);
    let ran = go(
        &rig,
        &[
            "agy",
            "--model",
            MODEL,
            "--account",
            "auto",
            "--session",
            "old-session",
            "--json",
            "--",
            "review",
        ],
        &watch(&clock),
        true,
    );
    let v = json_of(&ran);
    assert_eq!(ran.code, 0, "{} {}", ran.out, ran.err);
    assert_eq!(v["reply"], "Looks fine.");
    assert_eq!(v["retriedOn"], "second");
    assert_eq!(v["attemptAccounts"], json!(["first", "second"]));
    assert_eq!(v["quietSeconds"], 1260);
    assert_eq!(
        v["warnings"],
        json!([notchling_locale::delegate::stalled_retried(
            "first", "21", "second"
        )])
    );
    let spawned = rig.agy.spawned();
    assert_eq!(spawned.len(), 2);
    assert!(!spawned[0].requests("session/load").is_empty());
    assert!(spawned[1].requests("session/load").is_empty());
    assert_eq!(spawned[1].requests("session/new").len(), 1);
    let prompt = &spawned[1].requests("session/prompt")[0];
    assert!(prompt.to_string().contains("review"), "{prompt}");
    assert!(seen.first_killed_before_retry.load(Ordering::SeqCst));
    assert!(seen.gate_held_by_retry.load(Ordering::SeqCst));
    let rows = Ledger::new(&rig.root.join("data")).rows(None);
    assert_eq!(rows.len(), 1, "{rows:?}");
    assert_eq!(rows[0].fingerprint, "delegate:stalled:agy");
    let example = rows[0].hits[0].example.run.clone().unwrap();
    assert!(example.contains("first"), "{example}");
}

#[cfg(any(target_os = "macos", target_os = "linux"))]
#[test]
fn a_stalled_job_whose_processes_cant_all_be_stopped_is_not_retried() {
    crate::install_test_words();
    let clock = clock();
    let fake = quiet_once(clock.clone());
    fake.without_group();
    let mut rig = rig(fake);
    let dir = rig.root.join("quota");
    let seats = Arc::new(Seats { dir: dir.clone() });
    rig.deps.quota = Some(Source {
        dir,
        clock: || 1_800_000_000.0,
    });
    rig.deps.quota_switch = Some(seats.clone());
    rig.deps.pool = Some(seats);
    let ran = go(
        &rig,
        &[
            "agy",
            "--model",
            MODEL,
            "--account",
            "auto",
            "--json",
            "--",
            "review",
        ],
        &watch(&clock),
        false,
    );
    let v = json_of(&ran);
    assert_eq!(v["code"], "stalled", "{}", ran.out);
    assert!(v.get("retriedOn").is_none());
    assert_eq!(
        v["warnings"],
        json!([notchling_locale::delegate::stalled_not_retried(
            "first", "21"
        )])
    );
    let spawned = rig.agy.spawned();
    assert_eq!(spawned.len(), 1);
    assert!(spawned[0].killed());
}

#[cfg(any(target_os = "macos", target_os = "linux"))]
#[test]
fn a_stall_without_a_pool_says_whether_every_process_ended() {
    for grouped in [true, false] {
        let clock = clock();
        let fake = quiet_once(clock.clone());
        if !grouped {
            fake.without_group();
        }
        let rig = rig(fake);
        let ran = go(
            &rig,
            &["agy", "--model", MODEL, "--json", "--", "review"],
            &watch(&clock),
            false,
        );
        let v = json_of(&ran);
        assert_eq!(v["code"], "stalled", "{}", ran.out);
        if grouped {
            assert!(v.get("endedUnclean").is_none(), "{}", ran.out);
        } else {
            assert_eq!(v["endedUnclean"], true, "{}", ran.out);
        }
        assert_eq!(rig.agy.spawned().len(), 1);
    }
}

struct Queue {
    clock: Arc<FakeClock>,
    runs: Mutex<VecDeque<Vec<Step>>>,
}

impl ToolSpawner for Queue {
    fn spawn(&self, _: &TurnSpec) -> Result<Arc<dyn ToolProcess>, SpawnError> {
        let steps = self.runs.lock().unwrap().pop_front().unwrap_or_default();
        Ok(Arc::new(ScriptedProcess {
            clock: self.clock.clone(),
            cpu: None,
            steps: Mutex::new(steps.into()),
            stopped: Mutex::new(false),
            changed: Condvar::new(),
        }))
    }
}

fn changes_once(rig: &mut Rig) -> Arc<AtomicUsize> {
    let asks = Arc::new(AtomicUsize::new(0));
    let seen = asks.clone();
    rig.deps.review_loop = Some(ReviewLoop {
        gate: Arc::new(
            move |_: &std::path::Path, _: &GateAsk, _: Duration, _: &AtomicBool| {
                if seen.fetch_add(1, Ordering::SeqCst) == 0 {
                    Some(Ended::Changes(Reviewed {
                        by: Some("gpt-6.3-astra".into()),
                        findings: "- a.rs:3 misses a test".into(),
                        summary: "Checks failed: review failed: changes requested".into(),
                    }))
                } else {
                    Some(Ended::Green)
                }
            },
        ),
        state: Arc::new(|_: &std::path::Path| Some("tree".into())),
    });
    asks
}

#[test]
fn a_fix_round_that_goes_quiet_is_stopped_and_the_findings_are_kept() {
    crate::install_test_words();
    let clock = clock();
    let mut rig = rig(AcpFake::new());
    rig.deps.codex = Arc::new(Queue {
        clock: clock.clone(),
        runs: Mutex::new(VecDeque::from([
            vec![Step::Say(STARTED), Step::Say(MESSAGE), Step::Say(DONE)],
            vec![Step::Say(STARTED), Step::Pass(21), Step::Hang],
        ])),
    });
    let asks = changes_once(&mut rig);
    let started = Instant::now();
    let ran = go(
        &rig,
        &["codex", "--write", "--json", "--", "fix", "it"],
        &watch(&clock),
        true,
    );
    assert!(started.elapsed() < Duration::from_secs(15));
    let v = json_of(&ran);
    assert_eq!(v["code"], CHECKS_FAILED, "{}", ran.out);
    assert_eq!(v["quietSeconds"], 1260);
    assert_eq!(v["review"]["rounds"], 1);
    assert_eq!(v["review"]["findings"], "- a.rs:3 misses a test");
    assert!(v["warnings"]
        .as_array()
        .unwrap()
        .contains(&json!(notchling_locale::delegate::stalled("21"))));
    assert_eq!(asks.load(Ordering::SeqCst), 1);
    let rows = Ledger::new(&rig.root.join("data")).rows(None);
    assert!(
        rows.iter()
            .any(|r| r.fingerprint == "delegate:stalled:codex"),
        "{rows:?}"
    );
}

#[cfg(any(target_os = "macos", target_os = "linux"))]
#[test]
fn a_job_retried_after_a_stall_is_reviewed_but_not_fixed_on_the_active_account() {
    let clock = clock();
    let mut rig = rig(quiet_once(clock.clone()));
    let dir = rig.root.join("quota");
    let seats = Arc::new(Seats { dir: dir.clone() });
    rig.deps.quota = Some(Source {
        dir,
        clock: || 1_800_000_000.0,
    });
    rig.deps.quota_switch = Some(seats.clone());
    rig.deps.pool = Some(seats);
    let asks = changes_once(&mut rig);
    let ran = go(
        &rig,
        &[
            "agy",
            "--model",
            MODEL,
            "--account",
            "auto",
            "--write",
            "--json",
            "--",
            "review",
        ],
        &watch(&clock),
        false,
    );
    let v = json_of(&ran);
    assert_eq!(v["retriedOn"], "second", "{}", ran.out);
    assert_eq!(v["quietSeconds"], 1260);
    assert_eq!(v["code"], CHECKS_FAILED, "{}", ran.out);
    assert_eq!(v["review"]["findings"], "- a.rs:3 misses a test");
    assert_eq!(v["review"]["rounds"], 0);
    assert_eq!(asks.load(Ordering::SeqCst), 1);
    assert_eq!(rig.agy.spawned().len(), 2);
}

fn answers() -> AcpFake {
    AcpFake::with_responder(Arc::new(move |message: &Value, handle: &FakeHandle| {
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
                    "update": {"sessionUpdate": "agent_message_chunk", "content": {"text": "Looks fine."}}
                }}));
                reply(json!({"stopReason": "end_turn"}));
            }
            _ => {}
        }
    }))
}

fn seats_with_active_out(rig: &mut Rig) {
    let dir = rig.root.join("quota");
    let source = Source {
        dir: dir.clone(),
        clock: || 1_800_000_000.0,
    };
    let hit = notchling_engine::delegate::quota::detect_at(
        "⚠ Individual quota reached. Please upgrade your subscription… Resets in 4h41m",
        1_800_000_000.0,
    )
    .unwrap();
    notchling_engine::delegate::quota::mark_out(&source, Tool::Agy, Some(MODEL), &hit);
    let seats = Arc::new(Seats { dir });
    rig.deps.quota = Some(source);
    rig.deps.quota_switch = Some(seats.clone());
    rig.deps.pool = Some(seats);
}

#[cfg(any(target_os = "macos", target_os = "linux"))]
#[test]
fn a_job_on_another_accounts_seat_is_reviewed_but_not_fixed_on_the_active_account() {
    crate::install_test_words();
    let clock = clock();
    let mut rig = rig(answers());
    seats_with_active_out(&mut rig);
    let asks = changes_once(&mut rig);
    let ran = go(
        &rig,
        &[
            "agy",
            "--model",
            MODEL,
            "--account",
            "auto",
            "--write",
            "--json",
            "--",
            "review",
        ],
        &watch(&clock),
        false,
    );
    let v = json_of(&ran);
    assert_eq!(v["attemptAccounts"], json!(["second"]), "{}", ran.out);
    assert!(v.get("retriedOn").is_none());
    assert_eq!(v["code"], CHECKS_FAILED, "{}", ran.out);
    assert_eq!(v["review"]["findings"], "- a.rs:3 misses a test");
    assert_eq!(v["review"]["rounds"], 0);
    assert!(v["warnings"].as_array().unwrap().contains(&json!(
        notchling_locale::delegate::review_not_fixed_seat("second")
    )));
    assert_eq!(asks.load(Ordering::SeqCst), 1);
    assert_eq!(rig.agy.spawned().len(), 1);
}

#[cfg(any(target_os = "macos", target_os = "linux"))]
#[test]
fn a_stalled_job_is_not_retried_on_an_active_account_out_of_quota() {
    let clock = clock();
    let mut rig = rig(quiet_once(clock.clone()));
    seats_with_active_out(&mut rig);
    let ran = go(
        &rig,
        &[
            "agy",
            "--model",
            MODEL,
            "--account",
            "auto",
            "--json",
            "--",
            "review",
        ],
        &watch(&clock),
        false,
    );
    let v = json_of(&ran);
    assert_eq!(v["code"], "stalled", "{}", ran.out);
    assert!(v.get("retriedOn").is_none(), "{}", ran.out);
    assert_eq!(v["attemptAccounts"], json!(["second"]));
    assert_eq!(rig.agy.spawned().len(), 1);
}

struct BrokenSeats(Seats);

impl QuotaSwitch for BrokenSeats {
    fn current(&self, tool: Tool, deadline: Instant) -> Option<AccountQuota> {
        self.0.current(tool, deadline)
    }

    fn report(&self, tool: Tool, report: Report, deadline: Instant) -> Progress {
        self.0.report(tool, report, deadline)
    }

    fn agy_home(&self, _: &str, _: &Options, _: &mut Deps) -> Result<AgyFinish, String> {
        Err("no login".into())
    }
}

impl Pool for BrokenSeats {
    fn accounts(&self, tool: Tool, deadline: Instant) -> Vec<PoolAccount> {
        self.0.accounts(tool, deadline)
    }
}

#[cfg(any(target_os = "macos", target_os = "linux"))]
#[test]
fn a_stall_retry_whose_seat_cant_be_prepared_keeps_the_quiet_time_and_says_so() {
    crate::install_test_words();
    let clock = clock();
    let mut rig = rig(quiet_once(clock.clone()));
    let dir = rig.root.join("quota");
    let seats = Arc::new(BrokenSeats(Seats { dir: dir.clone() }));
    rig.deps.quota = Some(Source {
        dir,
        clock: || 1_800_000_000.0,
    });
    rig.deps.quota_switch = Some(seats.clone());
    rig.deps.pool = Some(seats);
    let ran = go(
        &rig,
        &[
            "agy",
            "--model",
            MODEL,
            "--account",
            "auto",
            "--json",
            "--",
            "review",
        ],
        &watch(&clock),
        false,
    );
    let v = json_of(&ran);
    assert_eq!(ran.code, 1, "{}", ran.out);
    assert!(v.get("retriedOn").is_none(), "{}", ran.out);
    assert_eq!(v["quietSeconds"], 1260, "{}", ran.out);
    assert!(v["warnings"].as_array().unwrap().contains(&json!(
        notchling_locale::delegate::stalled_retry_failed("first", "21")
    )));
    assert_eq!(rig.agy.spawned().len(), 1);
}

#[test]
fn a_stalled_fix_round_is_logged_with_the_jobs_account_and_model() {
    let clock = clock();
    let mut rig = rig(AcpFake::new());
    rig.deps.codex = Arc::new(Queue {
        clock: clock.clone(),
        runs: Mutex::new(VecDeque::from([
            vec![Step::Say(STARTED), Step::Say(MESSAGE), Step::Say(DONE)],
            vec![Step::Say(STARTED), Step::Pass(21), Step::Hang],
        ])),
    });
    let dir = rig.root.join("quota");
    let seats = Arc::new(Seats { dir: dir.clone() });
    rig.deps.quota = Some(Source {
        dir,
        clock: || 1_800_000_000.0,
    });
    rig.deps.quota_switch = Some(seats.clone());
    rig.deps.pool = Some(seats);
    changes_once(&mut rig);
    let ran = go(
        &rig,
        &[
            "codex", "--model", "gpt-test", "--write", "--json", "--", "fix", "it",
        ],
        &watch(&clock),
        true,
    );
    let v = json_of(&ran);
    assert_eq!(v["review"]["rounds"], 1, "{}", ran.out);
    let rows = Ledger::new(&rig.root.join("data")).rows(None);
    let row = rows
        .iter()
        .find(|r| r.fingerprint == "delegate:stalled:codex")
        .unwrap_or_else(|| panic!("{rows:?}"));
    let example = row.hits[0].example.run.clone().unwrap();
    assert!(example.contains("gpt-test, first:"), "{example}");
}

#[test]
fn a_job_on_a_named_account_is_not_retried() {
    let clock = clock();
    let mut rig = rig(quiet_once(clock.clone()));
    let dir = rig.root.join("quota");
    let seats = Arc::new(Seats { dir: dir.clone() });
    rig.deps.quota = Some(Source {
        dir,
        clock: || 1_800_000_000.0,
    });
    rig.deps.quota_switch = Some(seats.clone());
    rig.deps.pool = Some(seats);
    let ran = go(
        &rig,
        &[
            "agy",
            "--model",
            MODEL,
            "--account",
            "first",
            "--json",
            "--",
            "review",
        ],
        &watch(&clock),
        false,
    );
    let v = json_of(&ran);
    assert_eq!(v["code"], "stalled", "{}", ran.out);
    assert!(v.get("retriedOn").is_none());
    assert_eq!(rig.agy.spawned().len(), 1);
}
