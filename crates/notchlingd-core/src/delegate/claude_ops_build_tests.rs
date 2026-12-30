use super::*;
use crate::cluster_dispatch_delegate::{DelegateRunner, MakeDeps, RealDelegate};
use crate::delegate_claude_seat::ClaudeCall;
use notchling_engine::delegate::command::{self, Context};
use notchling_engine::delegate::deps::ClaudeTarget;
use notchling_engine::delegate::outcome::from_json;
use notchling_engine::delegate::real::{self, Folders};
use notchling_engine::tools::codex::fake::{FakeRun, FakeSpawner};
use notchling_engine::tools::codex::plan::TurnSpec;
use notchling_local_api::wire::ops::{DELEGATE_CLAUDE_ACCOUNT, DELEGATE_CLAUDE_STARTED};

struct Builds {
    s: Arc<Setup>,
    spawner: Arc<FakeSpawner>,
}

fn builds(tag: &str, lanes: Vec<LaneInfo>, enabled: &[&str]) -> Builds {
    let s = Arc::new(setup(tag, lanes, enabled));
    s.pids.run(CHILD, 2, CLI);
    std::fs::create_dir_all(s.dir.join("work")).unwrap();
    std::fs::write(s.dir.join("brief.md"), "build this").unwrap();
    let spawner = Arc::new(FakeSpawner::new());
    spawner.push(built());
    Builds { s, spawner }
}

const INIT: &str = r#"{"type":"system","subtype":"init","tools":[],"mcp_servers":[]}"#;
const LIMIT: &str = "Claude AI usage limit reached|1800086400";

fn built() -> FakeRun {
    let mut run = FakeRun::ok(&[
        INIT,
        r#"{"type":"result","subtype":"success","is_error":false,"result":"Built."}"#,
    ]);
    run.pid = Some(CHILD);
    run
}

fn at_limit() -> FakeRun {
    let said = json!({"type": "result", "subtype": "success", "is_error": true, "result": LIMIT});
    let mut run = FakeRun::ok(&[INIT, &said.to_string()]);
    run.exit.code = Some(1);
    run.pid = Some(CHILD);
    run
}

fn after_limits(tag: &str, hits: usize) -> Builds {
    let mut b = builds(tag, vec![lane("b")], &["a", "b"]);
    b.spawner = Arc::new(FakeSpawner::new());
    for _ in 0..hits {
        b.spawner.push(at_limit());
    }
    b.spawner.push(built());
    b
}

impl Builds {
    fn args(&self, tool: &str) -> Vec<String> {
        let path = |name: &str| self.s.dir.join(name).display().to_string();
        let mut args: Vec<String> = [tool, "--model", "opus", "--effort", "high"]
            .map(String::from)
            .to_vec();
        args.extend(claude_account::auto_args(tool));
        args.extend(["--write", "--folder"].map(String::from));
        args.push(path("work"));
        args.extend(["--reason", "upgrade", "--prompt-file"].map(String::from));
        args.push(path("brief.md"));
        args.extend(["--timeout", "3600", "--json"].map(String::from));
        args
    }

    fn make(&self) -> MakeDeps {
        let root = self.s.dir.clone();
        let spawner = self.spawner.clone();
        Arc::new(move |stop| {
            let folders = Folders {
                home: root.join("home"),
                codex_home: root.join("codex"),
                antigravity: root.join("agy"),
                claude_json: root.join("claude.json"),
                path: String::new(),
                network: false,
                continue_after_network: false,
                catalog_file: root.join("catalog.json"),
                quota_dir: None,
            };
            let mut deps = real::deps(&folders, stop);
            deps.codex_binary = None;
            deps.agy_binary = None;
            deps.claude = spawner.clone();
            deps.claude_binary = Some(root.join("claude"));
            deps
        })
    }

    fn call(&self, agent: bool) -> ClaudeCall {
        let s = self.s.clone();
        Arc::new(move |op, args| {
            let names = Names {
                agent,
                public: &|raw| Some(format!("acct-{raw}")),
            };
            match op {
                DELEGATE_CLAUDE_ACCOUNT => s.ops.account_as(&names, args, Some(CLI), T0),
                DELEGATE_CLAUDE_STARTED => s.ops.started(args, Some(CLI)),
                _ => s.ops.done(args, Some(CLI), T0).map(|_| json!({})),
            }
        })
    }

    fn delegate(&self, agent: bool) -> RealDelegate {
        let home = self.s.dir.join("home");
        RealDelegate::with_deps(self.s.dir.join("records"), home, self.make())
            .with_account(self.call(agent))
    }

    fn untouched(&self, tag: &str) {
        let fake = &self.s.fake;
        assert_eq!(fake.active_id().as_deref(), Some("a"), "{tag}");
        assert_eq!(fake.opened.load(Ordering::SeqCst), 0, "{tag}");
        assert!(fake.closed().is_empty(), "{tag}");
        assert!(!fake.synced.lock().unwrap().contains(&"a".into()), "{tag}");
        assert!(self.s.jobs().iter().all(|job| job.finished), "{tag}");
    }
}

fn config_dir(spec: &TurnSpec) -> Option<String> {
    let mut found = spec.env.iter().filter(|(k, _)| k == "CLAUDE_CONFIG_DIR");
    found.next().and_then(|(_, value)| value.clone())
}

#[test]
fn a_build_runs_on_an_account_that_is_on_and_switches_nothing() {
    let lane_b = Some(lane("b").path);
    let cases: [(&str, &[&str], f64, Option<String>); 3] = [
        ("other", &["a", "b"], 30.0, lane_b),
        ("other-full", &["a", "b"], 100.0, None),
        ("only-main", &["a"], 30.0, None),
    ];
    for (tag, enabled, used, dir) in cases {
        let b = builds(&format!("build-{tag}"), vec![lane("b")], enabled);
        *b.s.fake.session_of_b.lock().unwrap() = used;
        let (code, out, err) = b.delegate(true).run(&b.args("claude"));
        assert_eq!(code, 0, "{tag}: {out} {err}");
        assert_eq!(from_json(&out).unwrap().reply, "Built.");
        let specs = b.spawner.specs();
        assert_eq!(specs.len(), 1, "{tag}");
        assert_eq!(config_dir(&specs[0]), dir, "{tag}");
        assert!(!format!("{out}{err}").contains("@x.com"), "{tag}: {out}");
        let logged = std::fs::read_to_string(claude_log::path(&b.s.dir)).unwrap();
        assert_eq!(logged.lines().count(), 1, "{tag}: {logged}");
        let synced = b.s.fake.synced.lock().unwrap().clone();
        assert!(synced.iter().all(|id| id == "b"), "{tag}: {synced:?}");
        b.untouched(tag);
    }
}

#[test]
fn a_build_no_account_can_take_never_starts_and_says_why() {
    for agent in [true, false] {
        for (tag, enabled, code, why) in [
            ("none-on", &[][..], "no_account", "No Claude account is on"),
            (
                "needs-login",
                &["c"][..],
                "no_account",
                "No Claude account is on",
            ),
            (
                "signed-out",
                &["b"][..],
                "no_account",
                "b***@x***.com is signed out",
            ),
            ("full", &["b"][..], "no_room", "is at its limit"),
            (
                "off",
                &["b"][..],
                "no_account",
                "Claude is off for delegated work",
            ),
        ] {
            let b = builds(&format!("refused-{tag}-{agent}"), vec![lane("b")], enabled);
            match tag {
                "signed-out" => b.s.fake.failed.lock().unwrap().push("b".into()),
                "full" => *b.s.fake.session_of_b.lock().unwrap() = 100.0,
                "off" => {
                    let file = b.s.dir.join(SETTINGS_FILE);
                    let mut store = notchling_engine::settings::Settings::open(&file).unwrap();
                    store.set("delegateClaude", json!(false)).unwrap();
                }
                _ => {}
            }
            let (exit, out, err) = b.delegate(agent).run(&b.args("claude"));
            assert_eq!(exit, 1, "{tag}: {out}");
            let said = from_json(&out).expect("an outcome");
            assert!(said.never_started(), "{tag}: {out}");
            assert_eq!(said.code.as_deref(), Some(code), "{tag}");
            let error = said.error.unwrap();
            assert!(error.contains(why), "{tag}: {error}");
            assert_eq!(err.trim_end(), error, "{tag}");
            let all = format!("{out}{err}");
            assert!(!all.contains("notchling delegate claude"), "{tag}: {all}");
            assert!(!all.contains("@x.com"), "{tag}: {all}");
            assert!(b.spawner.specs().is_empty(), "{tag}");
            assert!(b.s.jobs().is_empty(), "{tag}");
            b.untouched(tag);
        }
    }
}

#[test]
fn a_build_gets_the_limits_the_command_gives() {
    let b = builds("build-limits", vec![lane("b")], &["b"]);
    let (code, out, _) = b.delegate(true).run(&b.args("claude"));
    assert_eq!(code, 0, "{out}");
    let typed = builds("build-limits-typed", vec![lane("b")], &["b"]);
    let mut deps = (typed.make())(Arc::new(AtomicBool::new(false)));
    deps.claude_target = Some(ClaudeTarget {
        account: "b".into(),
        email: "b@x.com".into(),
        masked: false,
        config_dir: Some(lane("b").path),
        job: "job-1".into(),
        reason: None,
    });
    let home = typed.s.dir.join("home");
    let ctx = Context {
        cwd: &typed.s.dir,
        home: Some(&home),
        depth: None,
        record: None,
    };
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let code = command::run(&typed.args("claude"), &ctx, deps, &mut out, &mut err);
    assert_eq!(code, 0);
    let (ours, theirs) = (b.spawner.specs().remove(0), typed.spawner.specs().remove(0));
    assert_eq!(ours.args, theirs.args);
    assert!(ours.args.iter().any(|a| a == "acceptEdits"));
    assert!(!ours.args.iter().any(|a| a.contains("bypass")));
    assert_eq!(ours.cwd, b.s.dir.join("work").display().to_string());
    assert_eq!(theirs.cwd, typed.s.dir.join("work").display().to_string());
    let names = |spec: &TurnSpec| -> Vec<String> {
        let mut names: Vec<String> = spec.env.iter().map(|(k, _)| k.clone()).collect();
        names.sort();
        names
    };
    assert_eq!(names(&ours), names(&theirs));
}

#[test]
fn a_build_on_another_tool_claims_no_account() {
    let b = builds("no-claim", vec![lane("b")], &["b"]);
    for tool in ["codex", "agy"] {
        let (exit, out, _) = b.delegate(true).run(&b.args(tool));
        assert_ne!(exit, 0, "{tool}: {out}");
    }
    assert!(b.s.jobs().is_empty());
    assert!(!claude_log::path(&b.s.dir).exists());
}

#[test]
fn a_build_whose_account_is_out_goes_on_with_the_next_one() {
    let b = after_limits("next-account", 1);
    let (code, out, err) = b.delegate(true).run(&b.args("claude"));
    assert_eq!(code, 0, "{out} {err}");
    assert_eq!(from_json(&out).unwrap().reply, "Built.");
    assert!(!format!("{out}{err}").contains("limit"), "{out} {err}");
    let specs = b.spawner.specs();
    let dirs: Vec<Option<String>> = specs.iter().map(config_dir).collect();
    assert_eq!(dirs, [Some(lane("b").path), None]);
    assert_eq!(specs[0].cwd, specs[1].cwd);
    b.untouched("next-account");
}

#[test]
fn a_build_that_finds_every_account_out_says_where_it_ran() {
    let b = after_limits("all-accounts-out", 2);
    let (code, out, err) = b.delegate(true).run(&b.args("claude"));
    assert_eq!(code, 1, "{out} {err}");
    let said = from_json(&out).expect("an outcome");
    assert_eq!(said.code.as_deref(), Some("no_room"));
    assert!(!said.never_started(), "{out}");
    assert_eq!(said.attempt_accounts.len(), 2, "{out}");
    assert!(!out.contains("@x.com"), "{out}");
    assert!(err.contains("at its limit"), "{err}");
    assert_eq!(b.spawner.specs().len(), 2);
    b.untouched("all-accounts-out");
}

#[test]
fn a_build_offered_the_account_that_is_out_ends_with_its_limit() {
    let b = after_limits("same-account", 1);
    let asked = Arc::new(Mutex::new(Vec::new()));
    let seen = asked.clone();
    let call: ClaudeCall = Arc::new(move |op, args| {
        seen.lock().unwrap().push((op.to_string(), args.clone()));
        Ok(json!({"id": "a", "email": "a***@x***.com", "job": "job-1", "masked": true}))
    });
    let home = b.s.dir.join("home");
    let real = RealDelegate::with_deps(b.s.dir.join("records"), home, b.make()).with_account(call);
    let (code, out, _) = real.run(&b.args("claude"));
    assert_eq!(code, 1, "{out}");
    let said = from_json(&out).expect("an outcome");
    assert!(!said.never_started(), "{out}");
    assert_eq!(said.code.as_deref(), Some("no_room"), "{out}");
    assert_eq!(said.attempt_accounts, ["a"]);
    assert_eq!(said.error.as_deref(), Some(LIMIT));
    assert_eq!(b.spawner.specs().len(), 1);
    let asked = asked.lock().unwrap();
    let ops: Vec<&str> = asked.iter().map(|(op, _)| op.as_str()).collect();
    let (claim, done) = (DELEGATE_CLAUDE_ACCOUNT, "delegate.claude_done");
    let wanted = [claim, DELEGATE_CLAUDE_STARTED, done, claim, done];
    assert_eq!(ops, wanted);
    assert_eq!(asked[4].1["error"], "The job did not run.");
}

#[test]
fn a_build_that_failed_on_its_next_account_is_not_at_a_limit() {
    let mut b = after_limits("next-failed", 1);
    b.spawner = Arc::new(FakeSpawner::new());
    let failed = json!({"type": "result", "is_error": true, "result": "It broke"});
    let mut broke = FakeRun::ok(&[INIT, &failed.to_string()]);
    broke.exit.code = Some(1);
    broke.pid = Some(CHILD);
    b.spawner.push(at_limit());
    b.spawner.push(broke);
    let (code, out, _) = b.delegate(true).run(&b.args("claude"));
    assert_eq!(code, 1, "{out}");
    assert_eq!(b.spawner.specs().len(), 2);
    let said = from_json(&out).expect("an outcome");
    assert_eq!(said.error.as_deref(), Some("It broke"));
    assert_ne!(said.code.as_deref(), Some("no_room"), "{out}");
}

#[test]
fn a_stopped_delegate_ends_its_run_and_starts_no_other() {
    let b = builds("stopped", vec![lane("b")], &["b"]);
    let mut held = FakeRun::held(&[INIT]);
    held.pid = Some(CHILD);
    let spawner = Arc::new(FakeSpawner::new());
    spawner.push(held);
    let b = Builds { s: b.s, spawner };
    let real = Arc::new(b.delegate(true));
    let (tx, ended) = std::sync::mpsc::channel();
    let (runner, args) = (real.clone(), b.args("claude"));
    b.spawner.on_spawn(Box::new({
        let real = real.clone();
        move || real.stop()
    }));
    std::thread::spawn(move || tx.send(runner.run(&args)));
    let wait = std::time::Duration::from_secs(15);
    let (code, out, _) = ended.recv_timeout(wait).expect("the run outlived the stop");
    assert_ne!(code, 0, "{out}");
    let (code, _, err) = real.run(&b.args("claude"));
    assert_eq!(code, crate::contract::BUSY);
    assert!(err.contains("quitting"), "{err}");
    assert_eq!(b.spawner.specs().len(), 1);
    assert_eq!(b.s.jobs().len(), 1);
    b.untouched("stopped");
}
