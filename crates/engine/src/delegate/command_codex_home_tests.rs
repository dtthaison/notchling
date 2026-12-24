use super::*;

impl crate::delegate::pool::Pool for Flow {
    fn accounts(&self, tool: Tool, _: Instant) -> Vec<crate::delegate::pool::PoolAccount> {
        assert_eq!(tool, self.tool);
        self.accounts
            .rows
            .iter()
            .map(|&(id, used)| crate::delegate::pool::PoolAccount {
                id: id.into(),
                label: id.into(),
                active: self.accounts.active_id().as_deref() == Some(id),
                reachable: true,
                session: Some(used),
                hits: self.quota.snapshot(id.to_owned(), self.now()).hits,
                ..Default::default()
            })
            .collect()
    }
}

#[test]
fn codex_full_pool_records_both_seats_without_starting_codex() {
    let mut rig = rig(AcpFake::new());
    let flow = Flow::new(
        Tool::Codex,
        LimitMode::NotifyAndSwitch,
        vec![("first", 100.0), ("second", 100.0)],
        &mut rig,
    );
    rig.deps.pool = Some(flow);
    rig.codex.push(FakeRun::ok(&[MESSAGE]));
    let ran = delegate(
        &rig,
        &["codex", "--timeout", "5", "--json", "--", "review"],
        None,
    );
    assert!(rig.codex.specs().is_empty());
    assert_eq!(ran.code, 1);
    let out: Value = serde_json::from_str(&ran.out).unwrap();
    assert_eq!(out["code"], "no_room");
    assert_eq!(out["triedAccounts"], json!(["first", "second"]));
    assert_eq!(out["skippedAccounts"].as_array().unwrap().len(), 2);
}

#[test]
fn explicit_named_agy_account_never_moves_to_another_seat() {
    let mut mid_run = agy_rig();
    let flow = Flow::new(
        Tool::Agy,
        LimitMode::NotifyAndSwitch,
        vec![("first", 61.0), ("second", 7.0)],
        &mut mid_run,
    );
    mid_run.deps.pool = Some(flow.clone());
    let ran = delegate(
        &mid_run,
        &[
            "agy",
            "--account",
            "first",
            "--model",
            MODEL,
            "--timeout",
            "8",
            "--json",
            "--",
            "review",
        ],
        None,
    );
    assert_eq!(ran.code, 1, "{}", ran.out);
    let out: Value = serde_json::from_str(&ran.out).unwrap();
    assert!(out.get("retriedOn").is_none(), "{out}");
    assert_eq!(mid_run.agy.spawned().len(), 1);
    assert!(flow.seat_log.lock().unwrap().is_empty());

    let mut pre_full = agy_rig();
    let full_flow = Flow::new(
        Tool::Agy,
        LimitMode::NotifyAndSwitch,
        vec![("first", 100.0), ("second", 7.0)],
        &mut pre_full,
    );
    pre_full.deps.pool = Some(full_flow.clone());
    let named_full = delegate(
        &pre_full,
        &[
            "agy",
            "--account",
            "first",
            "--model",
            MODEL,
            "--timeout",
            "8",
            "--json",
            "--",
            "review",
        ],
        None,
    );
    let out: Value = serde_json::from_str(&named_full.out).unwrap();
    assert!(out.get("retriedOn").is_none(), "{out}");
    assert_eq!(pre_full.agy.spawned().len(), 1);
    assert!(full_flow.seat_log.lock().unwrap().is_empty());
}

#[test]
fn a_named_agy_run_waits_for_the_shared_run_gate_like_any_other() {
    let mut rig = agy_rig();
    let _flow = Flow::new(
        Tool::Agy,
        LimitMode::NotifyAndSwitch,
        vec![("first", 10.0), ("second", 7.0)],
        &mut rig,
    );
    let switching = crate::delegate::quota_switch::try_gate(
        &rig.deps.quota.as_ref().unwrap().dir,
        Tool::Agy,
        true,
    )
    .unwrap();
    let ran = delegate(
        &rig,
        &[
            "agy",
            "--account",
            "first",
            "--timeout",
            "0.5",
            "--json",
            "--",
            "review",
        ],
        None,
    );
    assert!(rig.agy.spawned().is_empty(), "{}", ran.out);
    drop(switching);
}

#[cfg(unix)]
mod binary {
    use super::*;
    use crate::accounts::codex::store::SERVICE;
    use crate::accounts::codex::{login, testkit, CodexDeps, CodexPaths, CodexStore};
    use crate::accounts::generic_password::FakeKeychain;
    use crate::accounts::procs::{FakeApps, FakeProcs};
    use crate::delegate::quota_switch::try_gate;
    use crate::delegate::record;
    use crate::providers::FakeHttp;
    use crate::tools::codex::process::RealSpawner;
    use base64::{engine::general_purpose::STANDARD, Engine};
    use std::fs;
    use std::os::unix::fs::{MetadataExt, PermissionsExt};

    const SCRIPT: &str = r#"#!/bin/sh
set -eu
printf '%s\n' "$CODEX_HOME" >> homes
case "$CODEX_HOME" in
    "$PWD/../codex-home"|*/codex-home)
        echo '{"type":"thread.started","thread_id":"019e-s1"}'
        echo "Out of credits" >&2
        exit 1
        ;;
    */quota/codex-delegates/second) ;;
    *) exit 11 ;;
esac
case "$*" in *'cli_auth_credentials_store="file"'*) ;; *) exit 12 ;; esac
cmp -s expected "$CODEX_HOME/auth.json"
cmp -s ../codex-home/config.toml "$CODEX_HOME/config.toml"
cmp -s ../codex-home/models_cache.json "$CODEX_HOME/models_cache.json"
if [ "$2" = resume ]; then
    test -f "$CODEX_HOME/sessions/2026/12/12/rollout-2026-12-12T01-02-03-019e-s1.jsonl"
    test ! -e "$CODEX_HOME/sessions/2026/12/12/unrelated.jsonl"
else
    test ! -e "$CODEX_HOME/sessions"
fi
if [ -f turns ]; then
    mkdir -p "$CODEX_HOME/sessions/2026/12/12"
    echo own > "$CODEX_HOME/sessions/2026/12/12/rollout-2026-12-12T01-02-03-019e-s1.jsonl"
    echo '{"type":"thread.started","thread_id":"019e-s1"}'
    (n=0; while [ ! -e release ] && [ "$n" -lt 300 ]; do sleep 0.1; n=$((n + 1)); done) >/dev/null 2>&1 &
fi
if [ -f drop ]; then
    rm drop
    mkdir -p "$CODEX_HOME/sessions/2026/12/12"
    echo own > "$CODEX_HOME/sessions/2026/12/12/rollout-2026-12-12T01-02-03-019e-s1.jsonl"
    echo '{"type":"thread.started","thread_id":"019e-s1"}'
    echo '{"type":"turn.failed","error":{"message":"stream disconnected before completion: error sending request"}}'
    exit 1
fi
if [ -f renew ]; then
    cp renew "$CODEX_HOME/auth.json"
fi
echo '{"type":"item.completed","item":{"type":"agent_message","text":"done"}}'
"#;

    fn setup(active: f64) -> (Rig, Arc<Flow>, Arc<FakeKeychain>) {
        let (rig, flow, keychain, _) = setup_procs(active);
        (rig, flow, keychain)
    }

    fn setup_procs(active: f64) -> (Rig, Arc<Flow>, Arc<FakeKeychain>, Arc<FakeProcs>) {
        let mut rig = rig(AcpFake::new());
        let flow = Flow::new(
            Tool::Codex,
            LimitMode::NotifyAndSwitch,
            vec![("first", active), ("second", 10.0)],
            &mut rig,
        );
        let shared = &rig.deps.codex_home;
        fs::write(shared.join("config.toml"), b"model = 'fake'").unwrap();
        fs::write(shared.join("models_cache.json"), b"{}").unwrap();
        fs::write(
            shared.join("sessions/2026/12/12/unrelated.jsonl"),
            b"unrelated",
        )
        .unwrap();
        fs::write(shared.join("auth.json"), testkit::login(9e9)).unwrap();
        let saved = testkit::login_for("fixture", "other", "ws", 9e9, "initial");
        let keychain =
            Arc::new(FakeKeychain::new().with(SERVICE, "other:ws", &STANDARD.encode(&saved)));
        fs::write(rig.folder.join("expected"), saved).unwrap();
        fs::create_dir_all(rig.root.join("quota")).unwrap();
        fs::write(
            rig.root.join("quota/codex-left.json"),
            br#"{"held":"user-1:ws-1"}"#,
        )
        .unwrap();
        let procs = Arc::new(
            FakeProcs::new()
                .answer("/bin/ps -axo command=", "/bin/codex exec other")
                .answer(
                    "/bin/ps -axo pid=,etime=,command=",
                    "  55 00:01 /bin/codex exec other\n",
                ),
        );
        let store = CodexStore::new(
            CodexDeps {
                keychain: keychain.clone(),
                http: Arc::new(FakeHttp::new()),
                procs: procs.clone(),
                apps: Arc::new(FakeApps::new()),
                clock: Arc::new(|| NOW as f64),
            },
            CodexPaths {
                home: shared.clone(),
                data_dir: rig.root.clone(),
                state_dir: rig.root.join("quota"),
            },
        );
        assert!(!login::idle_for_auto_switch(&store.running_work()));
        *flow.store.lock().unwrap() = Some(store);
        let script = rig.root.join("codex");
        fs::write(&script, SCRIPT).unwrap();
        fs::set_permissions(&script, fs::Permissions::from_mode(0o700)).unwrap();
        rig.deps.codex_binary = Some(script);
        rig.deps.codex = Arc::new(RealSpawner);
        rig.deps.path = "/usr/bin:/bin".into();
        (rig, flow, keychain, procs)
    }

    fn run(rig: &Rig) -> (Value, record::Delegation) {
        let shared = rig.deps.codex_home.join("auth.json");
        let before = fs::metadata(&shared).unwrap();
        let (ran, dir) = super::super::super::delegate_recorded(
            rig,
            &["codex", "--timeout", "60", "--json", "--", "review"],
        );
        assert_eq!(ran.code, 0, "{}", ran.out);
        assert_eq!(fs::metadata(&shared).unwrap().ino(), before.ino());
        assert!(fs::read(&shared).unwrap() == testkit::login(9e9));
        let out: Value = serde_json::from_str(&ran.out).unwrap();
        assert_eq!(out["reply"], "done");
        assert_eq!(out["account"], "second");
        assert_eq!(out["triedAccounts"], json!(["first", "second"]));
        let record = record::read_all(&dir).pop().unwrap();
        assert_eq!(record.account.as_deref(), Some("second"));
        assert_eq!(record.tried_accounts, ["first", "second"]);
        assert_eq!(json!(record.skipped_accounts), out["skippedAccounts"]);
        assert_eq!(json!(record.attempt_accounts), out["attemptAccounts"]);
        assert!(!record.timed_out);
        (out, record)
    }

    #[test]
    fn active_full_starts_in_private_home_and_next_run_sees_rotation() {
        let (rig, flow, keychain) = setup(100.0);
        let renewed = testkit::login_for("fixture", "other", "ws", 9e9, "renewed");
        fs::write(rig.folder.join("renew"), &renewed).unwrap();
        let (_, record) = run(&rig);
        assert_eq!(record.attempt_accounts, ["second"]);
        assert!(keychain.get(SERVICE, "other:ws").unwrap() == STANDARD.encode(&renewed));
        let calls = || {
            keychain
                .calls()
                .into_iter()
                .filter(|s| s.starts_with("write "))
                .count()
        };
        assert_eq!(calls(), 1);
        fs::rename(rig.folder.join("renew"), rig.folder.join("expected")).unwrap();
        run(&rig);
        assert_eq!(calls(), 1);
        let dir = rig.root.join("quota/codex-delegates/second");
        assert_eq!(fs::metadata(&dir).unwrap().mode() & 0o777, 0o700);
        for file in ["config.toml", "models_cache.json", "delegate-codex.lock"] {
            assert_eq!(fs::metadata(dir.join(file)).unwrap().mode() & 0o777, 0o600);
        }
        let homes = fs::read_to_string(rig.folder.join("homes")).unwrap();
        assert_eq!(homes.lines().count(), 2);
        assert!(homes.lines().all(|s| s == dir.to_string_lossy()));
        assert!(flow.accounts.switches.lock().unwrap().is_empty());
    }

    #[test]
    fn a_private_run_the_network_cut_off_goes_on_in_the_same_home() {
        let (rig, _flow, _keychain) = setup(100.0);
        fs::write(rig.folder.join("drop"), b"").unwrap();
        let args = ["codex", "--timeout", "300", "--json", "--", "review"];
        let (ran, _dir) = super::super::super::delegate_recorded(&rig, &args);
        assert_eq!(ran.code, 0, "{}", ran.out);
        let out: Value = serde_json::from_str(&ran.out).unwrap();
        assert_eq!(
            (&out["reply"], &out["session"]),
            (&json!("done"), &json!("019e-s1"))
        );
        let homes = fs::read_to_string(rig.folder.join("homes")).unwrap();
        assert_eq!(homes.lines().count(), 2, "{homes}");
    }

    #[test]
    fn mid_run_hit_resumes_in_private_home_while_another_codex_is_live() {
        let (rig, flow, keychain) = setup(20.0);
        let _other = try_gate(&rig.root.join("quota"), Tool::Codex, false).unwrap();
        let (out, record) = run(&rig);
        assert_eq!(out["resumed"], true);
        assert_eq!(record.retried_on.as_deref(), Some("second"));
        assert_eq!(record.attempt_accounts, ["first", "second"]);
        assert!(flow.accounts.switches.lock().unwrap().is_empty());
        assert!(!keychain.calls().iter().any(|s| s.starts_with("write ")));
    }

    #[test]
    fn turns_a_newer_shared_copy_lacks_are_said_and_a_child_left_behind_never_holds_the_seat() {
        use crate::accounts::procs::{EnvSeen, Holder};
        use crate::providers::AccountProvider;
        use std::time::{Duration, SystemTime};
        let (rig, flow, keychain, procs) = setup_procs(100.0);
        fs::write(rig.folder.join("turns"), b"").unwrap();
        let renewed = testkit::login_for("fixture", "other", "ws", 9e9, "renewed");
        fs::write(rig.folder.join("renew"), &renewed).unwrap();
        let shared = rig
            .deps
            .codex_home
            .join("sessions/2026/12/12/rollout-2026-12-12T01-02-03-019e-s1.jsonl");
        fs::write(&shared, b"other turns").unwrap();
        fs::File::options()
            .write(true)
            .open(&shared)
            .unwrap()
            .set_modified(SystemTime::now() + Duration::from_secs(3600))
            .unwrap();
        let (out, _) = run(&rig);
        assert_eq!(
            out["warnings"],
            json!([crate::words::delegate::codex_session_not_copied()])
        );
        assert!(fs::read(&shared).unwrap() == b"other turns");
        let dir = rig.root.join("quota/codex-delegates/second");
        assert!(
            try_gate(&dir, Tool::Codex, true).is_ok(),
            "the child the run left behind doesn't hold the seat"
        );
        assert!(
            fs::read(dir.join("auth.json")).unwrap() == renewed,
            "finish leaves the login files for the sweep"
        );
        assert!(keychain.get(SERVICE, "other:ws").unwrap() == STANDARD.encode(&renewed));
        let store = flow.store.lock().unwrap();
        let store = store.as_ref().unwrap();
        let home = dir.to_string_lossy().into_owned();
        let holder = |command: &str| Holder {
            pid: 90,
            command: command.into(),
            value: home.clone(),
        };
        procs.set_env_seen(EnvSeen {
            held: vec![holder("/usr/local/bin/codex mcp-server")],
            unread: vec![],
        });
        assert!(
            store.switch_to("other:ws").unwrap_err().is_busy(),
            "a Codex still in the private home keeps its login from moving"
        );
        store.sync(true);
        assert!(dir.join("auth.json").is_file(), "in use: nothing is swept");
        procs.set_env_seen(EnvSeen {
            held: vec![holder("/bin/sh -c sleep 30"), holder("python3 serve.py")],
            unread: vec![],
        });
        store.sync(true);
        assert!(!dir.join("auth.json").exists() && !dir.join("login.id").exists());
        fs::write(rig.folder.join("release"), b"").unwrap();
    }

    #[test]
    fn same_login_lock_obeys_the_job_deadline() {
        let (rig, _, keychain) = setup(100.0);
        let dir = rig.root.join("quota/codex-delegates/second");
        let _other = try_gate(&dir, Tool::Codex, true).unwrap();
        let (ran, records) = super::super::super::delegate_recorded(
            &rig,
            &["codex", "--timeout", "0.2", "--json", "--", "review"],
        );
        assert_eq!(ran.code, 124);
        assert!(record::read_all(&records)[0].timed_out);
        assert!(keychain.calls().is_empty());
        assert!(!rig.folder.join("homes").exists());
    }
}
