use super::tests::{live, Rig};
use super::*;
use crate::account_asks::AccountAsks;
use crate::acting_ops_tests::FakeRoom;
use crate::codex_ops::{CodexSetup, StoreLanes};
use crate::consent_testkit::agent_caller;
use crate::limits_ops_tests::rig as limits_rig;
use crate::op_group::OpGroup;
use crate::providers_ops_tests::codex_login;
use notchling_engine::accounts::book::{self, Saved};
use notchling_engine::accounts::chunked::{self, Plain};
use notchling_engine::accounts::codex::store::lane::set_session_account;
use notchling_engine::accounts::codex::store::SERVICE;
use notchling_engine::accounts::codex::{CodexDeps, CodexPaths, CodexStore};
use notchling_engine::accounts::generic_password::{FakeKeychain, Keychain, KeychainError};
use notchling_engine::accounts::procs::{FakeApps, FakeProcs};
use notchling_engine::bridge::net::crypto::base64;
use notchling_engine::control::FakeLauncher;
use notchling_engine::docfile::DocFile;
use notchling_engine::providers::{
    AccountProvider, HttpClient, HttpRequest, HttpResponse, ProviderRegistry,
};
use notchling_engine::tools::codex::fake::FakeSpawner;
use notchling_local_api::ops;
use serde_json::json;
use std::sync::atomic::{AtomicUsize, Ordering};

struct CountingKeychain {
    inner: FakeKeychain,
    calls: AtomicUsize,
}

impl CountingKeychain {
    fn new() -> Self {
        Self {
            inner: FakeKeychain::new(),
            calls: AtomicUsize::new(0),
        }
    }

    fn calls(&self) -> usize {
        self.calls.load(Ordering::SeqCst)
    }

    fn reset(&self) {
        self.calls.store(0, Ordering::SeqCst);
    }
}

impl Keychain for CountingKeychain {
    fn read(&self, service: &str, account: &str) -> Option<String> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        self.inner.read(service, account)
    }

    fn read_checked(&self, service: &str, account: &str) -> Result<Option<String>, KeychainError> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        self.inner.read_checked(service, account)
    }

    fn write(&self, service: &str, account: &str, value: &str) -> Result<(), KeychainError> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        self.inner.write(service, account, value)
    }

    fn delete(&self, service: &str, account: &str) -> Result<(), KeychainError> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        self.inner.delete(service, account)
    }
}

struct ScriptedUsageHttp(AtomicUsize);

impl HttpClient for ScriptedUsageHttp {
    fn send(&self, _request: &HttpRequest) -> Result<HttpResponse, String> {
        self.0.fetch_add(1, Ordering::SeqCst);
        let body = json!({
            "plan_type": "plus",
            "rate_limit": {
                "primary_window": {"used_percent": 15, "limit_window_seconds": 18000, "reset_at": 1_800_000_000}
            }
        });
        Ok(HttpResponse {
            status: 200,
            body: body.to_string().into_bytes(),
        })
    }
}

#[cfg(unix)]
#[test]
fn live_lanes_summary_filters_org_masks_ids_and_reads_no_keychain_or_procs() {
    let keychain = Arc::new(CountingKeychain::new());
    let procs = Arc::new(FakeProcs::new());
    let http = Arc::new(ScriptedUsageHttp(AtomicUsize::new(0)));
    let store_slot: Arc<std::sync::Mutex<Option<Arc<CodexStore>>>> = Arc::default();
    let (kc_for_reg, procs_for_reg, http_for_reg, slot_for_reg) = (
        keychain.clone(),
        procs.clone(),
        http.clone(),
        store_slot.clone(),
    );
    let rig: Rig = live("live-codex-summary", move |data| {
        let root = data.parent().unwrap();
        let codex_home = root.join("codex");
        let state_dir = root.join("codex-state");
        std::fs::create_dir_all(&codex_home).unwrap();
        std::fs::create_dir_all(&state_dir).unwrap();
        let a1 = codex_login("alice.secret@acme.invalid", "u-active", "ws-1");
        let a2 = codex_login("bob.secret@acme.invalid", "u-spare", "ws-2");
        let a3 = codex_login("carol.secret@globex.invalid", "u-other", "ws-3");
        std::fs::write(codex_home.join("auth.json"), &a1).unwrap();
        chunked::write(
            &Plain(kc_for_reg.as_ref()),
            SERVICE,
            "u-active:ws-1",
            &base64(&a1),
        )
        .unwrap();
        chunked::write(
            &Plain(kc_for_reg.as_ref()),
            SERVICE,
            "u-spare:ws-2",
            &base64(&a2),
        )
        .unwrap();
        chunked::write(
            &Plain(kc_for_reg.as_ref()),
            SERVICE,
            "u-other:ws-3",
            &base64(&a3),
        )
        .unwrap();
        let book = DocFile::new(data, book::CODEX_DOC, state_dir.join("codex.json"));
        book::write_accounts(
            &book,
            &[
                Saved {
                    id: "u-active:ws-1".into(),
                    email: "alice.secret@acme.invalid".into(),
                    plan: Some("plus".into()),
                    organization: None,
                },
                Saved {
                    id: "u-spare:ws-2".into(),
                    email: "bob.secret@acme.invalid".into(),
                    plan: Some("pro".into()),
                    organization: None,
                },
                Saved {
                    id: "u-other:ws-3".into(),
                    email: "carol.secret@globex.invalid".into(),
                    plan: Some("plus".into()),
                    organization: None,
                },
            ],
        );
        let store = Arc::new(CodexStore::new(
            CodexDeps {
                keychain: kc_for_reg,
                http: http_for_reg,
                procs: procs_for_reg,
                apps: Arc::new(FakeApps::new()),
                clock: Arc::new(|| 1_794_000_000.0),
            },
            CodexPaths {
                home: codex_home,
                state_dir,
                data_dir: data.to_path_buf(),
            },
        ));
        *slot_for_reg.lock().unwrap() = Some(store.clone());
        let mut registry = ProviderRegistry::new();
        registry.register(store);
        registry
    });
    let store = store_slot.lock().unwrap().take().unwrap();
    let data = rig.w.d.0.join("data");
    let home = rig.w.d.0.join("home");
    let codex_home = rig.w.d.0.join("codex");
    let state_dir = rig.w.d.0.join("codex-state");
    let book = DocFile::new(&data, book::CODEX_DOC, state_dir.join("codex.json"));
    book::write_accounts(
        &book,
        &[
            Saved {
                id: "u-active:ws-1".into(),
                email: "alice.secret@acme.invalid".into(),
                plan: Some("plus".into()),
                organization: Some(rig.acme.clone()),
            },
            Saved {
                id: "u-spare:ws-2".into(),
                email: "bob.secret@acme.invalid".into(),
                plan: Some("pro".into()),
                organization: Some(rig.acme.clone()),
            },
            Saved {
                id: "u-other:ws-3".into(),
                email: "carol.secret@globex.invalid".into(),
                plan: Some("plus".into()),
                organization: Some(rig.other.clone()),
            },
        ],
    );
    rig.orgs
        .set_organization(Kind::Codex, "u-active:ws-1", &rig.acme)
        .unwrap();
    rig.orgs
        .set_organization(Kind::Codex, "u-spare:ws-2", &rig.acme)
        .unwrap();
    rig.orgs
        .set_organization(Kind::Codex, "u-other:ws-3", &rig.other)
        .unwrap();
    store.sync(true);
    set_session_account(&data, "s-1", "u-spare:ws-2").unwrap();
    set_session_account(&data, "s-2", "u-spare:ws-2").unwrap();

    let (_tmp, _flag, _, limits_raw) = limits_rig();
    let limits = Arc::new(limits_raw);
    let lanes = Arc::new(StoreLanes::new(store.clone(), data.clone(), &limits));
    let codex = Arc::new(CodexOps::new(
        Arc::new(crate::acting::Acting::in_memory(true)),
        CodexSetup {
            codex_home,
            home: home.clone(),
            data_dir: data.clone(),
            fixture: true,
        },
        Arc::new(FakeSpawner::new()),
        Arc::new(FakeLauncher::new()),
        Arc::new(FakeRoom::default()),
    ));
    codex.attach_store_lanes(lanes);
    let every = Arc::new(EverySession::none());
    let live_book = LiveBook::new(
        &rig.w.ops,
        rig.book.providers.clone(),
        rig.book.acting.clone(),
        rig.orgs.clone(),
        &data.join("daemon"),
        rig.w.flag.clone(),
        &home,
    )
    .with_codex(codex, every);
    let asks = AccountAsks::new(
        rig.consent.clone(),
        Arc::new(live_book),
        rig.asks.follow().clone(),
    );

    keychain.reset();
    http.0.store(0, Ordering::SeqCst);
    let procs_before = procs.calls().len();

    let reply = asks
        .call(&agent_caller(), ops::LANES_SUMMARY, &json!({}))
        .unwrap();
    let codex_rows = reply["codexAccounts"].as_array().unwrap();
    assert_eq!(codex_rows.len(), 2, "{reply}");
    let text = reply.to_string();
    for secret in [
        "u-active:ws-1",
        "u-spare:ws-2",
        "u-other:ws-3",
        "alice.secret@acme.invalid",
        "bob.secret@acme.invalid",
        "carol.secret@globex.invalid",
    ] {
        assert!(!text.contains(secret), "{secret} leaked in {text}");
    }
    let active_slug = rig.book.id(ProviderId::CODEX, "u-active:ws-1").unwrap();
    let spare_slug = rig.book.id(ProviderId::CODEX, "u-spare:ws-2").unwrap();
    let active = codex_rows.iter().find(|r| r["id"] == active_slug).unwrap();
    let spare = codex_rows.iter().find(|r| r["id"] == spare_slug).unwrap();
    assert_eq!(active["active"], true);
    assert_eq!(active["sessions"], 0);
    assert_eq!(active["signedIn"], true);
    assert_eq!(spare["active"], false);
    assert_eq!(spare["sessions"], 2);
    assert_eq!(spare["signedIn"], true);
    assert_eq!(keychain.calls(), 0, "lanes.summary must not read Keychain");
    assert_eq!(
        procs.calls().len(),
        procs_before,
        "lanes.summary must not spawn procs"
    );
    assert_eq!(http.0.load(Ordering::SeqCst), 0);
}
