use std::path::Path;
use std::sync::{Arc, Mutex};

#[test]
fn only_a_claude_brain_gets_the_gateway_and_every_turn_is_reported() {
    use notchling_work::bots::personal::gateway::MCP_FILE;
    let dir = temp("gateway-brain");
    let home = dir.join("Personal").join("assistant");
    std::fs::create_dir_all(&home).expect("home");
    let told: Arc<Mutex<Vec<(bool, String)>>> = Arc::default();
    let sink = told.clone();
    let run: Run = Arc::new(|_: &[String], _: &(dyn Fn(u32) + Sync)| {
        Ok(json!({"ok": true, "reply": "Yes."}).to_string())
    });
    let brain = DelegateBrain::new(run, Procs::default(), dir.join("prompts"))
        .with_gateway(Some(dir.join("notchling")))
        .with_turns(Arc::new(move |edge: TurnEdge<'_>| {
            if let TurnEdge::Begin { start, .. } = edge {
                let one = (start.owner, start.tool.to_string());
                sink.lock().expect("told").push(one);
            }
            Ok(())
        }));
    let claude = pick("claude", ACTIVE_ACCOUNT);
    let _ = brain
        .start(&req(&home, None, Some(&claude)))
        .expect("claude");
    assert!(home.join(MCP_FILE).is_file());
    let codex = pick("codex", ACTIVE_ACCOUNT);
    let mut routine = req(&home, None, Some(&codex));
    routine.owner = false;
    let _ = brain.start(&routine).expect("codex");
    assert!(!home.join(MCP_FILE).exists());
    assert_eq!(
        *told.lock().expect("told"),
        vec![(true, "claude".to_string()), (false, "codex".to_string())]
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_turn_whose_guard_cannot_be_kept_never_reaches_the_brain() {
    let dir = temp("guard-brain");
    let home = dir.join("Personal").join("assistant");
    std::fs::create_dir_all(&home).expect("home");
    let ran = Arc::new(Mutex::new(0));
    let count = ran.clone();
    let run: Run = Arc::new(move |_: &[String], _: &(dyn Fn(u32) + Sync)| {
        *count.lock().expect("ran") += 1;
        Ok(json!({"ok": true, "reply": "Yes."}).to_string())
    });
    let kept = Arc::new(Mutex::new(false));
    let keeps = kept.clone();
    let brain = DelegateBrain::new(run, Procs::default(), dir.join("prompts")).with_turns(
        Arc::new(move |edge: TurnEdge<'_>| match edge {
            TurnEdge::Begin { .. } if !*keeps.lock().expect("kept") => {
                Err(GUARD_UNSAVED.to_string())
            }
            _ => Ok(()),
        }),
    );
    let claude = pick("claude", ACTIVE_ACCOUNT);
    let refused = brain.start(&req(&home, None, Some(&claude)));
    assert_eq!(refused.err().as_deref(), Some(GUARD_UNSAVED));
    assert_eq!(*ran.lock().expect("ran"), 0);
    *kept.lock().expect("kept") = true;
    assert!(brain.start(&req(&home, None, Some(&claude))).is_ok());
    assert_eq!(*ran.lock().expect("ran"), 1);
    let mut marked = req(&home, None, Some(&claude));
    marked.guard.marks = RunMarks::OUTSIDE;
    let refused = brain.start(&marked);
    assert_eq!(refused.err().as_deref(), Some(GUARD_UNSET));
    assert_eq!(*ran.lock().expect("ran"), 1);
    let _ = std::fs::remove_dir_all(&dir);
}

use notchling_engine::limits::report::UsageReport;
use notchling_engine::limits::sources::{ProviderAccountInfo, ProviderSource};
use notchling_work::bots::personal::brain::Choice;
use notchling_work::bots::personal::taint::{RunMarks, GUARD_UNSAVED, GUARD_UNSET};
use notchling_work::bots::personal::turns::{BrainEvent, Spawner, TurnRequest};
use serde_json::json;

use crate::bots_first_asks::FirstAsks;
use crate::bots_personal_brain::{
    args_of, choices_of, events_of, key_of, process_run, write_private, DelegateBrain, Procs, Run,
    TurnEdge, ACTIVE_ACCOUNT, BUSY, PROMPT_FILE,
};
use crate::bots_personal_wire::{brain_exe, hold_sink, pool_args, pool_from, tool_of, HoldSource};

#[test]
fn a_test_daemon_can_name_its_brain_program() {
    let own = crate::bots_personal_wire::own_exe();
    assert!(own.is_some());
    assert_eq!(
        own,
        std::env::current_exe().and_then(std::fs::canonicalize).ok()
    );
    assert_eq!(brain_exe(Some(std::ffi::OsString::new())), own);
    assert_eq!(brain_exe(None), own);
    let fake = std::path::PathBuf::from("/tmp/fake-brain.sh");
    let named = brain_exe(Some(fake.clone().into_os_string()));
    if cfg!(debug_assertions) {
        assert_eq!(named, Some(fake));
    } else {
        assert_eq!(named, own);
    }
}

struct NoAccounts;

impl ProviderSource for NoAccounts {
    fn sync_usage(&self) {}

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
        panic!("a switch was made");
    }
}

#[test]
fn a_limit_hit_mid_turn_becomes_a_hold_the_next_pick_sees() {
    let (_tmp, _flag, _room, limits) = crate::limits_ops_tests::rig();
    limits.set_antigravity(Arc::new(NoAccounts), Box::new(|| true));
    let limits = Arc::new(limits);
    let now_ms = crate::cluster_invite::now_ms();
    let sink = hold_sink(limits.clone(), Arc::new(move || now_ms));
    sink("agy:work", Some(now_ms + 3_600_000));
    sink("nothing:x", None);
    let holds = HoldSource { limits }.holds(now_ms as f64 / 1000.0);
    let keys: Vec<(String, String)> = holds
        .iter()
        .map(|h| (h.tool.clone(), h.account.clone()))
        .collect();
    assert_eq!(keys, vec![("agy".to_string(), "work".to_string())]);
    assert!(holds.iter().all(|h| h.until > now_ms));
}

#[test]
fn a_turn_whose_claim_is_refused_leaves_no_hit_on_an_account() {
    let (_tmp, _flag, _room, limits) = crate::limits_ops_tests::rig();
    let limits = Arc::new(limits);
    let now_ms = crate::cluster_invite::now_ms();
    let sink = hold_sink(limits.clone(), Arc::new(move || now_ms));
    sink("claude:auto", None);
    sink("claude:work", None);
    assert!(limits.claude_hits(now_ms as f64 / 1000.0).is_empty());
}

fn pick(tool: &str, account: &str) -> Choice {
    Choice {
        tool: tool.into(),
        account: account.into(),
        model: "m1".into(),
        effort: "high".into(),
        window: Some(1000),
    }
}

fn req<'a>(home: &'a Path, resume: Option<&'a str>, p: Option<&'a Choice>) -> TurnRequest<'a> {
    TurnRequest {
        bot: "assistant",
        home,
        prompt: "hello",
        resume,
        config_hash: "h",
        pick: p,
        owner: true,
        guard: Default::default(),
    }
}

#[test]
fn a_turn_runs_through_notchling_delegate_with_the_picked_account_and_session() {
    let home = Path::new("bots").join("assistant");
    let p = pick("claude", "work");
    let file = Path::new("prompts").join("turn.txt");
    let args = args_of(&req(&home, Some("s1"), Some(&p)), &p, &file);
    let at = |flag: &str| {
        args.iter()
            .position(|a| a == flag)
            .and_then(|i| args.get(i + 1))
            .cloned()
    };
    assert_eq!(&args[..2], &["delegate".to_string(), "claude".to_string()]);
    assert_eq!(at("--account").as_deref(), Some("work"));
    assert_eq!(at("--session").as_deref(), Some("s1"));
    assert_eq!(at("--model").as_deref(), Some("m1"));
    assert_eq!(
        at("--folder").map(std::path::PathBuf::from),
        Some(home.clone())
    );
    assert!(args.contains(&"--json".to_string()));
    assert_eq!(
        at(PROMPT_FILE).map(std::path::PathBuf::from),
        Some(file.clone())
    );
    assert!(!args.iter().any(|a| a.contains("hello")));
    assert!(!args.contains(&"--".to_string()));
    let agy = pick("agy", ACTIVE_ACCOUNT);
    let args = args_of(&req(&home, None, Some(&agy)), &agy, &file);
    assert!(!args.contains(&"--account".to_string()));
    assert!(!args.contains(&"--session".to_string()));
}

#[test]
fn the_delegate_result_becomes_turn_events() {
    let done = json!({"ok": true, "session": "s2", "reply": "Hi.", "tokens": 42}).to_string();
    assert_eq!(
        events_of(&done, false, 0),
        vec![
            BrainEvent::Accepted {
                session: Some("s2".into())
            },
            BrainEvent::Usage { context_tokens: 42 },
            BrainEvent::Text("Hi.".into()),
            BrainEvent::Done,
        ]
    );
    let limit =
        json!({"ok": false, "error": "Claude: usage limit reached, resets in 2h"}).to_string();
    let events = events_of(&limit, false, 1_000);
    assert!(matches!(events.last(), Some(BrainEvent::Limit { .. })));
    let lost =
        json!({"ok": false, "error": "No conversation found with session ID: s1"}).to_string();
    assert_eq!(events_of(&lost, true, 0), vec![BrainEvent::Lost]);
    assert!(matches!(
        events_of(&lost, false, 0).last(),
        Some(BrainEvent::Failed { .. })
    ));
    assert!(matches!(
        events_of("not json", false, 0).as_slice(),
        [BrainEvent::Failed { .. }]
    ));
}

fn failure(exit: i64, reason: &str) -> serde_json::Value {
    json!({"error": {"exit": exit, "code": "forbidden", "reason": reason, "message": "No."}})
}

#[test]
fn a_refused_claim_is_a_limit_to_wait_out_until_the_reset_it_names() {
    let mut full = failure(4, "limit_reached");
    let limit = |reset_at| BrainEvent::Limit { reset_at };
    assert_eq!(events_of(&full.to_string(), true, 1_000), [limit(None)]);
    full["error"]["resetsAt"] = json!(7_000.5);
    assert_eq!(
        events_of(&full.to_string(), true, 1_000),
        [limit(Some(7_000_500))]
    );
    full["result"] = json!({"ok": false, "error": "usage limit reached"});
    assert_eq!(
        events_of(&full.to_string(), true, 1_000),
        [
            BrainEvent::Accepted { session: None },
            limit(Some(7_000_500))
        ]
    );
}

#[test]
fn a_turn_that_was_refused_or_failed_says_the_reason_the_command_line_gave() {
    for reason in ["signed_out", "switch_off", "unknown_account"] {
        let said = events_of(&failure(4, reason).to_string(), false, 0);
        let reason = reason.to_string();
        assert_eq!(said, [BrainEvent::Refused { reason }]);
    }
    for (exit, given, shown) in [
        (3, "not_running", "not_running"),
        (1, "failed", "brain_failed"),
    ] {
        let said = events_of(&failure(exit, given).to_string(), false, 0);
        let reason = shown.to_string();
        assert_eq!(said, [BrainEvent::Failed { reason }]);
    }
}

#[test]
fn only_a_refused_claim_on_a_named_account_is_known_to_have_run_nothing() {
    let dir = temp("refused");
    let refused = |account: &str, answer: serde_json::Value| {
        let run: Run =
            Arc::new(move |_: &[String], _: &(dyn Fn(u32) + Sync)| Ok(answer.to_string()));
        let brain = DelegateBrain::new(run, Procs::default(), dir.join("prompts"));
        let p = pick("claude", account);
        let run = brain
            .start(&req(Path::new("h"), None, Some(&p)))
            .expect("start");
        run.refused()
    };
    let full = failure(4, "limit_reached");
    let limit = Some(BrainEvent::Limit { reset_at: None });
    assert_eq!(refused("work", full.clone()), limit);
    for account in ["auto", ACTIVE_ACCOUNT] {
        assert_eq!(refused(account, full.clone()), None, "{account}");
    }
    let mut ran = full;
    ran["result"] = json!({"ok": false});
    assert_eq!(refused("work", ran), None);
    assert_eq!(refused("work", failure(1, "failed")), None);
    assert_eq!(refused("work", json!({"ok": true, "reply": "Hi."})), None);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn the_runner_needs_a_pick_and_passes_its_args_to_the_process() {
    let seen: Arc<Mutex<Vec<Vec<String>>>> = Arc::new(Mutex::new(Vec::new()));
    let keep = seen.clone();
    let dir = temp("runner");
    let run: Run = Arc::new(move |args: &[String], _: &(dyn Fn(u32) + Sync)| {
        let at = args.iter().position(|a| a == PROMPT_FILE).expect("flag");
        let text = std::fs::read_to_string(&args[at + 1]).expect("prompt file");
        keep.lock().expect("seen").push(vec![args[1].clone(), text]);
        Ok(json!({"ok": true, "reply": "Yes."}).to_string())
    });
    let brain = DelegateBrain::new(run, Procs::default(), dir.join("prompts"));
    let home = Path::new("h");
    assert!(brain.start(&req(home, None, None)).is_err());
    let p = pick("codex", ACTIVE_ACCOUNT);
    let mut events = brain.start(&req(home, None, Some(&p))).expect("start");
    let mut all = Vec::new();
    while let Some(e) = events.next() {
        all.push(e);
    }
    assert_eq!(all.last(), Some(&BrainEvent::Done));
    assert_eq!(
        seen.lock().expect("seen")[0],
        vec!["codex".to_string(), "hello".to_string()]
    );
    assert_eq!(
        std::fs::read_dir(dir.join("prompts")).expect("dir").count(),
        0
    );
    let _ = std::fs::remove_dir_all(&dir);
}

fn temp(name: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("nl-brain-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("dir");
    dir
}

#[cfg(unix)]
#[test]
fn the_prompt_file_is_private() {
    use std::os::unix::fs::PermissionsExt;
    let dir = temp("private");
    let file = dir.join("p.txt");
    write_private(&file, "secret prompt").expect("write");
    let mode = std::fs::metadata(&file).expect("meta").permissions().mode();
    assert_eq!(mode & 0o777, 0o600);
    assert!(write_private(&file, "again").is_err());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn one_turn_at_a_time_per_conversation_and_stop_frees_it() {
    let (go_tx, go_rx) = std::sync::mpsc::channel::<()>();
    let (in_tx, in_rx) = std::sync::mpsc::channel::<()>();
    let gate = Mutex::new((go_rx, in_tx));
    let run: Run = Arc::new(move |_: &[String], _: &(dyn Fn(u32) + Sync)| {
        let g = gate.lock().expect("gate");
        let _ = g.1.send(());
        let _ = g.0.recv_timeout(std::time::Duration::from_secs(5));
        Ok(json!({"ok": true}).to_string())
    });
    let dir = temp("busy");
    let procs = Procs::default();
    let brain = Arc::new(DelegateBrain::new(run, procs.clone(), dir.join("prompts")));
    let home = dir.join("home");
    let p = pick("claude", "work");
    let first = {
        let brain = brain.clone();
        let home = home.clone();
        let p = p.clone();
        std::thread::spawn(move || brain.start(&req(&home, None, Some(&p))).is_ok())
    };
    in_rx
        .recv_timeout(std::time::Duration::from_secs(5))
        .expect("first runs");
    let second = brain.start(&req(&home, None, Some(&p)));
    assert_eq!(second.err().as_deref(), Some(BUSY));
    assert!(procs.busy(&key_of(&home)));
    assert!(procs.kill(&key_of(&home)));
    assert!(!procs.busy(&key_of(&home)));
    let token = procs.reserve(&key_of(&home)).expect("free after stop");
    assert_eq!(procs.busy_count(), 1);
    go_tx.send(()).expect("go");
    assert!(first.join().expect("first"));
    assert!(procs.busy(&key_of(&home)));
    procs.release(&key_of(&home), token);
    assert_eq!(procs.busy_count(), 0);
    let _ = std::fs::remove_dir_all(&dir);
}

#[cfg(unix)]
#[test]
fn what_the_assistant_starts_says_a_bot_asks() {
    let run = process_run(std::path::PathBuf::from("sh"), 20);
    let args = ["-c", "printf %s \"$NOTCHLING_DELEGATE_BOT\""].map(String::from);
    assert_eq!(run(&args, &|_| {}).as_deref(), Ok("1"));
}

#[cfg(unix)]
#[test]
fn stop_kills_the_whole_process_group() {
    let procs = Procs::default();
    let key = "conv";
    let token = procs.reserve(key).expect("slot");
    let run = process_run(std::path::PathBuf::from("/bin/sh"), 60);
    let (pid_tx, pid_rx) = std::sync::mpsc::channel::<u32>();
    let (done_tx, done_rx) = std::sync::mpsc::channel::<Result<String, String>>();
    let keep = procs.clone();
    std::thread::spawn(move || {
        let pid_tx = Mutex::new(pid_tx);
        let started = move |pid: u32| {
            keep.started(key, token, pid);
            let _ = pid_tx.lock().expect("pid").send(pid);
        };
        let args = vec!["-c".to_string(), "sleep 60 & sleep 60".to_string()];
        let _ = done_tx.send(run(&args, &started));
    });
    pid_rx
        .recv_timeout(std::time::Duration::from_secs(5))
        .expect("started");
    std::thread::sleep(std::time::Duration::from_millis(300));
    let begun = std::time::Instant::now();
    assert!(procs.kill(key));
    let _ended = done_rx
        .recv_timeout(std::time::Duration::from_secs(8))
        .expect("the run ends once its group is killed");
    assert!(begun.elapsed() < std::time::Duration::from_secs(5));
}

#[test]
fn the_pool_comes_from_delegate_models_and_leaves_the_claude_account_to_the_claim() {
    let seen: Arc<Mutex<Vec<Vec<String>>>> = Arc::new(Mutex::new(Vec::new()));
    let keep = seen.clone();
    let run: Run = Arc::new(move |args: &[String], _: &(dyn Fn(u32) + Sync)| {
        keep.lock().expect("seen").push(args.to_vec());
        Ok(json!({"role": "judge", "picks": [
            {"tool": "claude", "model": "opus", "effort": "high", "account": "b"},
            {"tool": "agy", "model": "gemini", "effort": "high"},
        ]})
        .to_string())
    });
    let window = |tool: &str, _model: &str| (tool == "claude").then_some(200_000);
    let asks = FirstAsks::default();
    let pool = pool_from(&run, "judge", (&asks, 0.0), &window).expect("pool");
    let keys: Vec<String> = pool.iter().map(Choice::key).collect();
    assert_eq!(keys, vec!["claude:auto", "agy:active"]);
    assert_eq!(pool[0].window, Some(200_000));
    assert_eq!(pool[1].window, None);
    assert_eq!(seen.lock().expect("seen")[0], pool_args("judge"));
    assert!(choices_of(&json!({}), &window).is_empty());
    assert_eq!(tool_of("agy").map(|t| t.raw()), Some("agy"));
    let failing: Run = Arc::new(|_: &[String], _: &(dyn Fn(u32) + Sync)| Err("gone".into()));
    assert_eq!(
        pool_from(&failing, "judge", (&asks, 0.0), &window)
            .err()
            .as_deref(),
        Some("gone")
    );
}

#[test]
fn a_turn_of_the_assistant_is_no_session_of_the_users() {
    use notchling_engine::sessions::own_runs::is_own_run;
    let dir = temp("own-run");
    let home = notchling_work::bots::personal::home_for(&dir, "Personal", "assistant");
    let home = home.expect("home").root().to_path_buf();
    let p = pick("codex", ACTIVE_ACCOUNT);
    let args = args_of(&req(&home, None, Some(&p)), &p, Path::new("turn.txt"));
    let at = args.iter().position(|a| a == "--folder").expect("folder");
    assert!(!is_own_run(&args[at + 1]), "a folder of the user's");
    std::fs::write(dir.join(notchling_engine::store::DB_NAME), "").expect("data folder");
    assert!(is_own_run(&args[at + 1]), "{}", args[at + 1]);
    let _ = std::fs::remove_dir_all(&dir);
}
