use super::*;
use crate::acting_ops_tests::FakeRoom;
use crate::cost_ops::CostSetup;
use crate::delegate_claude_cli::DID_NOT_RUN;
use crate::inbox_ops::InboxOps;
use crate::layout::Layout;
use crate::limits_ops_tests::{Claude, NoJobs, TempDir};
use crate::switches::{SwitchFlag, ACCOUNTS, ACCOUNTS_OFF};
use notchling_engine::delegate::claude_run;
use notchling_engine::delegate::options::Options;
use notchling_engine::delegate::real::{self, Folders};
use notchling_engine::settings::Settings;
use notchling_engine::tools::codex::fake::{FakeRun, FakeSpawner};
use serde_json::json;
use std::path::Path;
use std::sync::atomic::AtomicBool;
use std::sync::Mutex;

type Calls = Arc<Mutex<Vec<(String, Value)>>>;

fn answering(account: Result<Value, ApiError>) -> (ClaudeCall, Calls) {
    let calls = Calls::default();
    let seen = calls.clone();
    let call: ClaudeCall = Arc::new(move |op, args| {
        seen.lock().unwrap().push((op.to_string(), args.clone()));
        match op {
            DELEGATE_CLAUDE_ACCOUNT => account.clone(),
            _ => Ok(json!({"ok": true})),
        }
    });
    (call, calls)
}

fn picked() -> Value {
    json!({"id": "acct-1", "email": "b@example.com", "configDir": "/lanes/b", "job": "job-1"})
}

fn deps(root: &Path, spawner: Arc<FakeSpawner>) -> Deps {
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
    let mut deps = real::deps(&folders, Arc::new(AtomicBool::new(false)));
    deps.claude = spawner;
    deps.claude_binary = Some(root.join("claude"));
    deps.tools_off = true;
    deps
}

fn options() -> Options {
    Options {
        tool: Tool::Claude,
        prompt: "review this".into(),
        model: None,
        effort: None,
        folder: "/nowhere".into(),
        out: None,
        write: false,
        map: false,
        session: None,
        timeout: Duration::from_secs(60),
        commands: Vec::new(),
    }
}

fn ops(calls: &Calls) -> Vec<String> {
    calls
        .lock()
        .unwrap()
        .iter()
        .map(|(op, _)| op.clone())
        .collect()
}

fn plain(told: &Asked) -> Ask<'_> {
    Ask {
        model: None,
        bot: false,
        write: false,
        told,
    }
}

#[test]
fn a_claim_is_judged_by_all_that_was_asked_at_the_pick() {
    let told = Asked {
        role: Some("code".into()),
        urgent: false,
        waiting_since: Some(1_800_000_000.0),
    };
    let root = tempfile::tempdir().unwrap();
    let sent = |new_choice: bool, told: &Asked| {
        let (call, calls) = answering(Ok(picked()));
        let mut deps = deps(root.path(), Arc::new(FakeSpawner::new()));
        deps.new_choice = new_choice;
        let ask = Ask {
            bot: true,
            ..plain(told)
        };
        claim(&call, &mut deps, Duration::from_secs(900), ask).expect("an account");
        let first = calls.lock().unwrap()[0].1.clone();
        first
    };
    let mut wanted = json!({"account": "auto", "timeout_secs": 900, "bot": true,
                            "choice": "new", "role": "code", "write": false,
                            "urgent": false, "waiting_since": 1_800_000_000.0});
    assert_eq!(sent(true, &told), wanted);
    let read = crate::delegate_claude_ops::claim_of(&wanted, root.path(), Vec::new());
    assert_eq!(read.asked, told);
    let urgent = Asked {
        urgent: true,
        ..told.clone()
    };
    wanted["urgent"] = json!(true);
    assert_eq!(sent(true, &urgent), wanted);
    let before = json!({"account": "auto", "timeout_secs": 900, "bot": true});
    assert_eq!(sent(false, &Asked::default()), before);
}

#[test]
fn a_job_from_another_program_claims_by_what_it_was_given_each_time() {
    use crate::cluster_dispatch_delegate::{DelegateRunner, RealDelegate};
    let root = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(root.path().join("home")).unwrap();
    let folder = [root.path().to_str().unwrap()];
    let line = ["claude", "--json", "--write", "--no-checks", "--folder"];
    let rest = ["--for", "fix", "--waiting-since", "1800000000", "--", "fix"];
    let args = line.iter().chain(&folder).chain(&rest);
    let args: Vec<String> = args.map(|word| word.to_string()).collect();
    let sent = |new_choice: bool| {
        let (call, calls) = answering(Ok(picked()));
        let spawner = Arc::new(FakeSpawner::new());
        for _ in 0..2 {
            let mut run = FakeRun::ok(&[
                r#"{"type":"system","subtype":"init","tools":[],"mcp_servers":[]}"#,
                r#"{"type":"result","subtype":"success","is_error":true,"result":"Claude AI usage limit reached|1800086400"}"#,
            ]);
            run.exit.code = Some(1);
            run.pid = Some(4242);
            spawner.push(run);
        }
        let (base, claude) = (root.path().to_path_buf(), spawner.clone());
        let make = Arc::new(move |_| {
            let mut made = deps(&base, claude.clone());
            made.new_choice = new_choice;
            made.tools_off = false;
            made
        });
        let home = root.path().join("home");
        let runner = RealDelegate::with_deps(root.path().join("records"), home, make);
        let said = runner.with_account(call).run(&args);
        let calls = calls.lock().unwrap();
        let claims = calls.iter().filter(|(op, _)| op == DELEGATE_CLAUDE_ACCOUNT);
        let claims = claims.map(|(_, args)| args.clone());
        (claims.collect::<Vec<Value>>(), said)
    };
    let (claims, said) = sent(true);
    assert!(claims.len() > 1, "a second login after the limit: {said:?}");
    for claim in &claims {
        assert_eq!(claim["choice"], "new", "{claim}");
        assert_eq!(claim["role"], "fix", "{claim}");
        assert_eq!(claim["write"], true, "{claim}");
        assert_eq!(claim["waiting_since"], json!(1_800_000_000.0), "{claim}");
    }
    let (claims, said) = sent(false);
    assert!(claims.len() > 1, "as many with the switch off: {said:?}");
    for claim in claims {
        for key in ["choice", "role", "write", "urgent", "waiting_since"] {
            assert!(claim.get(key).is_none(), "{key} as before: {claim}");
        }
    }
}

#[test]
fn a_run_that_ends_well_reports_started_and_done_once() {
    let (call, calls) = answering(Ok(picked()));
    let spawner = Arc::new(FakeSpawner::new());
    let mut run = FakeRun::ok(&[
        r#"{"type":"system","subtype":"init","tools":[],"mcp_servers":[]}"#,
        r#"{"type":"result","subtype":"success","is_error":false,"result":"Fine."}"#,
    ]);
    run.pid = Some(4242);
    spawner.push(run);
    let root = tempfile::tempdir().unwrap();
    let mut deps = deps(root.path(), spawner);
    let seat = claim(
        &call,
        &mut deps,
        Duration::from_secs(900),
        plain(&Asked::default()),
    )
    .expect("an account");
    let outcome = claude_run::run(&options(), &deps);
    drop(seat);
    assert_eq!(outcome.error, None);
    assert_eq!(outcome.account.as_deref(), Some("b@example.com"));
    assert_eq!(
        ops(&calls),
        [
            DELEGATE_CLAUDE_ACCOUNT,
            DELEGATE_CLAUDE_STARTED,
            DELEGATE_CLAUDE_DONE
        ]
    );
    let seen = calls.lock().unwrap();
    assert_eq!(seen[0].1, json!({"account": "auto", "timeout_secs": 900}));
    assert_eq!(seen[1].1, json!({"job": "job-1", "pid": 4242}));
    assert_eq!(seen[2].1["ok"], true);
}

#[test]
fn a_run_that_never_starts_closes_the_claim() {
    let (call, calls) = answering(Ok(picked()));
    let spawner = Arc::new(FakeSpawner::new());
    let root = tempfile::tempdir().unwrap();
    let mut deps = deps(root.path(), spawner.clone());
    deps.claude_binary = None;
    let seat = claim(
        &call,
        &mut deps,
        Duration::from_secs(900),
        plain(&Asked::default()),
    )
    .expect("an account");
    claude_run::run(&options(), &deps);
    assert_eq!(ops(&calls), [DELEGATE_CLAUDE_ACCOUNT]);
    drop(seat);
    assert_eq!(ops(&calls), [DELEGATE_CLAUDE_ACCOUNT, DELEGATE_CLAUDE_DONE]);
    let done = calls.lock().unwrap()[1].1.clone();
    assert_eq!(done["job"], "job-1");
    assert_eq!(done["ok"], false);
    assert_eq!(done["error"], DID_NOT_RUN);
    assert!(spawner.specs().is_empty());
}

#[test]
fn a_refused_claim_keeps_its_code_and_fills_nothing() {
    let refusal = |code: &str, resets: Option<f64>| {
        let mut reply = json!({"refused": {"code": code, "message": "No room.", "ask": "Wait."}});
        if let Some(at) = resets {
            reply["refused"]["resetsAt"] = json!(at);
        }
        Ok(reply)
    };
    let cases = [
        (
            refusal("limit_reached", Some(1_800_000_000.0)),
            Unseated::Limit {
                resets_at: Some(1_800_000_000.0),
                why: "No room.".into(),
            },
        ),
        (
            refusal("limit_reached", None),
            Unseated::Limit {
                resets_at: None,
                why: "No room.".into(),
            },
        ),
        (
            refusal("switch_off", None),
            Unseated::Refused("No room.".into()),
        ),
        (
            Err(ApiError::internal("Accounts are off.")),
            Unseated::Refused("Accounts are off.".into()),
        ),
    ];
    for (reply, wanted) in cases {
        let (call, calls) = answering(reply);
        let root = tempfile::tempdir().unwrap();
        let mut deps = deps(root.path(), Arc::new(FakeSpawner::new()));
        let refused = claim(
            &call,
            &mut deps,
            Duration::from_secs(900),
            plain(&Asked::default()),
        )
        .err();
        assert_eq!(refused, Some(wanted));
        assert!(deps.claude_target.is_none());
        assert_eq!(ops(&calls), [DELEGATE_CLAUDE_ACCOUNT]);
    }
}

fn limits(tmp: &TempDir, enabled: &[&str]) -> Arc<LimitsOps> {
    let root = tmp.path("root");
    let layout = Layout::resolve(None, Some(root.as_os_str()), || None).unwrap();
    std::fs::create_dir_all(&layout.data_dir).unwrap();
    let mut store = Settings::open(&layout.data_dir.join("settings.json")).unwrap();
    store.set("delegateClaudeAccounts", json!(enabled)).unwrap();
    let cost = CostSetup {
        roots: Vec::new(),
        cache_data: None,
        account_log: tmp.path("account-log.json"),
        catalog: Arc::new(notchling_engine::catalog::Catalog::built_in()),
    };
    let room = Arc::new(FakeRoom::default());
    let inbox = InboxOps::new(tmp.path("inbox"), room.clone());
    let flag = SwitchFlag::off(ACCOUNTS, ACCOUNTS_OFF);
    let ops = LimitsOps::for_daemon(&layout, flag, room, cost.service(), inbox);
    ops.set_claude(Arc::new(Claude::default()), Arc::new(NoJobs));
    ops
}

#[test]
fn a_masked_call_names_no_address_and_no_accounts_that_are_off() {
    let ask = json!({"account": "auto", "timeout_secs": 900});
    let tmp = TempDir::new("masked-seat");
    let reply = masked_call_of(limits(&tmp, &["me"]))(DELEGATE_CLAUDE_ACCOUNT, &ask).unwrap();
    assert_eq!(reply["email"], "m***@x***.com", "{reply}");
    assert_eq!(reply["masked"], true);
    assert!(!reply.to_string().contains("me@x.com"), "{reply}");

    let more = notchling_locale::delegate::CLAUDE_MORE.get();
    let tmp = TempDir::new("masked-none");
    let limits = limits(&tmp, &[]);
    let plain = call_of(limits.clone())(DELEGATE_CLAUDE_ACCOUNT, &ask).unwrap();
    assert!(plain.to_string().contains(more), "{plain}");
    let masked = masked_call_of(limits)(DELEGATE_CLAUDE_ACCOUNT, &ask).unwrap();
    assert_eq!(masked["refused"]["code"], "switch_off");
    assert!(!masked.to_string().contains(more), "{masked}");
}
