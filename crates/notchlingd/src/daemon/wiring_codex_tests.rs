use super::daemon_wiring::Wired;
use crate::acting_ops_tests::FakeRoom;
use crate::codex_ops::StoreLanes;
use crate::daemon::FirstScan;
use crate::every_session::EverySession;
use crate::layout::Layout;
use crate::limits_ops_tests::rig as limits_rig;
use notchling_engine::accounts::codex::store::lane::set_session_account;
use notchling_engine::accounts::codex::{CodexDeps, CodexPaths, CodexStore};
use notchling_engine::accounts::generic_password::FakeKeychain;
use notchling_engine::accounts::ids::AccountIds;
use notchling_engine::accounts::procs::{FakeApps, FakeProcs};
use notchling_engine::providers::{FakeHttp, ProviderId};
use notchling_local_api::{ops, Caller, ClientKind, Handler, Tier};
use serde_json::{json, Value};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

struct Root(PathBuf);

impl Drop for Root {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[test]
fn agent_sessions_list_others_returns_opaque_codex_account_id() {
    let root = std::env::temp_dir().join(format!("nl-wiring-codex-opaque-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let layout = Layout::resolve(None, Some(root.as_os_str()), || None).unwrap();
    let _root = Root(root);
    let fixture = crate::every_session_tests::Fixture {
        dir: crate::limits_ops_tests::TempDir::new("wiring-codex-opaque"),
        layout: layout.clone(),
    };
    let raw_session = crate::every_session_tests::CODEX_ID;
    let raw_account = "u-secret:ws-9";
    fixture.codex(raw_session, None, "Fix opaque id");
    set_session_account(&layout.data_dir, raw_session, raw_account).unwrap();

    let w = Wired::build(
        &layout,
        Arc::new(Mutex::new(json!([]))),
        Arc::new(FakeRoom::default()),
        (0, 0),
    );
    let store = Arc::new(CodexStore::new(
        CodexDeps {
            keychain: Arc::new(FakeKeychain::new()),
            http: Arc::new(FakeHttp::new()),
            procs: Arc::new(FakeProcs::new()),
            apps: Arc::new(FakeApps::new()),
            clock: Arc::new(|| 1_794_000_000.0),
        },
        CodexPaths {
            home: layout.codex_dir(),
            state_dir: layout.data_dir.join("codex-state"),
            data_dir: layout.data_dir.clone(),
        },
    ));
    let (_tmp, _flag, _, limits_raw) = limits_rig();
    let store_lanes = Arc::new(StoreLanes::new(
        store,
        layout.data_dir.clone(),
        Arc::new(limits_raw),
    ));
    let every = Arc::new(EverySession::new(&layout));
    every.attach_codex_account(store_lanes.session_accounts_lookup());
    let ops = w
        .ops(
            &layout,
            Arc::new(Mutex::new(json!([]))),
            FirstScan::open(),
            Duration::ZERO,
        )
        .with_every(every);
    let agent = Caller {
        tier: Tier::Agent,
        client: ClientKind::Cli,
        peer: None,
        pid: Some(99),
    };
    let listed = ops
        .call(&agent, ops::SESSIONS_LIST, &json!({"tools": "others"}))
        .unwrap();
    let row = listed
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["id"] == format!("codex:{raw_session}"))
        .expect("codex row");
    let text = row.to_string();
    assert!(!text.contains(raw_account), "raw account id leaked: {text}");
    let expected = AccountIds::in_dir(&layout.data_dir.join("daemon"))
        .id(ProviderId::CODEX, raw_account)
        .unwrap();
    assert_eq!(row["account"]["id"], Value::String(expected));
    w.close();
}
