use super::daemon_wiring::Wired;
use crate::account_asks::AccountAsks;
use crate::account_asks_live::LiveBook;
use crate::acting_ops_tests::FakeRoom;
use crate::codex_ops::{CodexOps, CodexSetup, StoreLanes};
use crate::consent_testkit::{agent_caller, verified};
use crate::daemon::FirstScan;
use crate::every_session::EverySession;
use crate::every_session_tests::CODEX_ID;
use crate::layout::Layout;
use crate::limits_ops_tests::rig as limits_rig;
use crate::op_group::OpGroup;
use notchling_engine::accounts::book::{self, Saved};
use notchling_engine::accounts::codex::store::lane::{set_session_account, RECORD_DOC};
use notchling_engine::accounts::codex::{CodexDeps, CodexPaths, CodexStore};
use notchling_engine::accounts::generic_password::FakeKeychain;
use notchling_engine::accounts::ids::AccountIds;
use notchling_engine::accounts::procs::{FakeApps, FakeProcs};
use notchling_engine::control::FakeLauncher;
use notchling_engine::docfile::DocFile;
use notchling_engine::organizations::{Kind, Organizations};
use notchling_engine::providers::{FakeHttp, ProviderId};
use notchling_engine::store::put_doc;
use notchling_engine::tools::codex::fake::FakeSpawner;
use notchling_local_api::{bind_identity, ops, AgentIdentity, Caller, ClientKind, Handler, Tier};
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

const SPARE: &str = "u-spare:ws-2";
const OTHER: &str = "u-other:ws-3";
const EMAILS: [(&str, &str); 2] = [
    (SPARE, "bob.secret@acme.invalid"),
    (OTHER, "carol.secret@globex.invalid"),
];

struct Daemon {
    layout: Layout,
    wired: Wired,
    ops: crate::daemon::Ops,
    codex: Arc<CodexOps>,
    every: Arc<EverySession>,
    acme: String,
    globex: String,
    _fixture: crate::every_session_tests::Fixture,
    _root: Root,
}

impl Drop for Daemon {
    fn drop(&mut self) {
        self.wired.close();
    }
}

fn daemon(tag: &str, account: &str) -> Daemon {
    let root = std::env::temp_dir().join(format!("nl-wiring-codex-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let layout = Layout::resolve(None, Some(root.as_os_str()), || None).unwrap();
    let root = Root(root);
    let fixture = crate::every_session_tests::Fixture {
        dir: crate::limits_ops_tests::TempDir::new(&format!("wiring-codex-{tag}")),
        layout: layout.clone(),
    };
    fixture.codex(CODEX_ID, None, "Fix opaque id");
    let state_dir = layout.data_dir.join("codex-state");
    let saved = EMAILS.map(|(id, email)| Saved {
        id: id.into(),
        email: email.into(),
        plan: None,
        organization: None,
    });
    let doc = DocFile::new(
        &layout.data_dir,
        book::CODEX_DOC,
        state_dir.join("codex.json"),
    );
    book::write_accounts(&doc, &saved);
    let orgs = Organizations::new(&layout.data_dir);
    let acme = orgs.create("acme", None, None).unwrap();
    let globex = orgs.create("globex", None, None).unwrap();
    orgs.set_organization(Kind::Codex, SPARE, &acme).unwrap();
    orgs.set_organization(Kind::Codex, OTHER, &globex).unwrap();
    set_session_account(&layout.data_dir, CODEX_ID, account).unwrap();

    let sessions = || Arc::new(Mutex::new(json!([])));
    let wired = Wired::build(&layout, sessions(), Arc::new(FakeRoom::default()), (0, 0));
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
            state_dir,
            data_dir: layout.data_dir.clone(),
        },
    ));
    let (_tmp, _flag, _, limits) = limits_rig();
    let lanes = StoreLanes::new(store, layout.data_dir.clone(), &Arc::new(limits));
    let lanes = Arc::new(lanes);
    let every = Arc::new(EverySession::new(&layout));
    every.attach_codex_account(lanes.session_accounts_lookup());
    let codex = Arc::new(CodexOps::new(
        Arc::new(crate::acting::Acting::in_memory(true)),
        CodexSetup {
            codex_home: layout.codex_dir(),
            home: layout.home(),
            data_dir: layout.data_dir.clone(),
            fixture: true,
        },
        Arc::new(FakeSpawner::new()),
        Arc::new(FakeLauncher::new()),
        Arc::new(FakeRoom::default()),
    ));
    codex.attach_store_lanes(lanes);
    let ops = wired
        .ops(&layout, sessions(), FirstScan::open(), Duration::ZERO)
        .with_codex(codex.clone())
        .with_every(every.clone());
    Daemon {
        layout,
        wired,
        ops,
        codex,
        every,
        acme,
        globex,
        _fixture: fixture,
        _root: root,
    }
}

impl Daemon {
    fn listed(&self, tier: Tier, tools: &str) -> Value {
        let caller = Caller {
            tier,
            client: match tier {
                Tier::App => ClientKind::App,
                _ => ClientKind::Cli,
            },
            peer: None,
            pid: Some(99),
        };
        let args = json!({"tools": tools});
        let (told, _) = self
            .ops
            .call_with_extras(&caller, ops::SESSIONS_LIST, &args);
        let told = told.unwrap();
        assert_eq!(
            told,
            self.ops.call(&caller, ops::SESSIONS_LIST, &args).unwrap()
        );
        told
    }

    fn id(&self, raw: &str) -> String {
        AccountIds::in_dir(&self.layout.data_dir.join("daemon"))
            .id(ProviderId::CODEX, raw)
            .unwrap()
    }
}

fn agent_of(organization: &str) -> AgentIdentity {
    let mut identity = verified("s");
    identity.organization = Some(organization.to_string());
    identity
}

fn codex_row(listed: &Value) -> Value {
    let rows = listed.as_array().unwrap();
    let row = rows.iter().find(|r| r["id"] == format!("codex:{CODEX_ID}"));
    row.expect("codex row").clone()
}

fn label_of(row: &Value) -> String {
    row["account"]["label"].as_str().unwrap().to_string()
}

#[test]
fn the_app_sees_the_account_of_every_moved_codex_session() {
    let d = daemon("app", OTHER);
    for tools in ["others", "all"] {
        let listed = d.listed(Tier::App, tools);
        let row = codex_row(&listed);
        assert_eq!(row["account"]["id"], d.id(OTHER), "{tools}");
        assert!(label_of(&row).contains("@g"), "{row}");
        let text = listed.to_string();
        for raw in [OTHER, EMAILS[1].1] {
            assert!(!text.contains(raw), "{raw} leaked in {text}");
        }
    }
}

#[test]
fn an_agent_sees_no_account_of_another_organization() {
    let d = daemon("other-org", OTHER);
    let label = label_of(&codex_row(&d.listed(Tier::App, "others")));
    let id = d.id(OTHER);
    let unverified = AgentIdentity {
        verified: false,
        ..agent_of(&d.globex)
    };
    let readers = [
        Some(agent_of(&d.acme)),
        Some(agent_of("personal")),
        Some(verified("s")),
        Some(unverified),
        Some(AgentIdentity::shell()),
        None,
    ];
    for reader in readers {
        let who = format!("{reader:?}");
        let _bound = bind_identity(reader);
        for tools in ["others", "all"] {
            let listed = d.listed(Tier::Agent, tools);
            let row = codex_row(&listed);
            assert!(row.get("account").is_none(), "{who} {tools}: {row}");
            assert!(row["accountRevision"].as_u64() > Some(0), "{who}: {row}");
            let text = listed.to_string();
            for hidden in [label.as_str(), id.as_str(), OTHER, EMAILS[1].1] {
                assert!(!text.contains(hidden), "{who} {tools}: {hidden} in {text}");
            }
        }
    }
}

#[test]
fn an_agent_sees_the_accounts_of_its_own_organization() {
    let d = daemon("own-org", SPARE);
    let _bound = bind_identity(Some(agent_of(&d.acme)));
    for tools in ["others", "all"] {
        let listed = d.listed(Tier::Agent, tools);
        let row = codex_row(&listed);
        assert_eq!(row["account"]["id"], d.id(SPARE), "{tools}");
        let text = listed.to_string();
        for raw in [SPARE, EMAILS[0].1] {
            assert!(!text.contains(raw), "{raw} leaked in {text}");
        }
    }
}

fn refused_move(d: &Daemon, to: &str) -> (String, String) {
    let book = LiveBook::new(
        &d.wired.accounts,
        d.wired.providers.clone(),
        d.wired.acting.clone(),
        Organizations::new(&d.layout.data_dir).with_home(&d.layout.home()),
        &d.layout.data_dir.join("daemon"),
        d.wired.switches.accounts.clone(),
        &d.layout.home(),
    )
    .with_codex(d.codex.clone(), d.every.clone());
    let consent = d.wired.consent.clone();
    consent.bind_identity(Arc::new(|_| agent_of("personal")));
    let asks = AccountAsks::new(consent, Arc::new(book), d.wired.account_follow.clone());
    let args = json!({
        "action": "move",
        "args": {"session": format!("codex:{CODEX_ID}"), "to": to},
    });
    let refused = asks.call(&agent_caller(), ops::ACCOUNTS_REQUEST, &args);
    let refused = refused.unwrap_err();
    let data = refused.data.unwrap_or_default();
    let reason = data["reason"].as_str().unwrap_or_default().to_string();
    let told = json!({"message": refused.message, "data": data});
    (reason, told.to_string())
}

fn put_record(d: &Daemon, text: &str) {
    put_doc(&d.layout.data_dir, RECORD_DOC, text).unwrap();
}

#[test]
fn an_agent_gets_no_card_for_a_removed_account_of_another_organization() {
    let gone = "u-gone:ws-8";
    let d = daemon("ask-removed", SPARE);
    let entry = json!({"session": CODEX_ID, "account": gone, "organization": d.globex});
    let record = json!({"version": 1, "revision": 5, "sessions": [entry]});
    put_record(&d, &record.to_string());

    let (reason, told) = refused_move(&d, "active");

    assert_eq!(reason, "never", "{told}");
    for hidden in [gone, d.id(gone).as_str(), d.globex.as_str()] {
        assert!(!told.contains(hidden), "{hidden} leaked in {told}");
    }
}

#[test]
fn an_agent_never_moves_a_session_whose_record_is_damaged() {
    let d = daemon("ask-damaged", SPARE);
    let wrong = json!({"version": 1, "revision": 5,
        "sessions": [{"session": CODEX_ID, "account": 5}]});
    for text in ["{broken".to_string(), wrong.to_string()] {
        put_record(&d, &text);
        let (reason, told) = refused_move(&d, "active");
        assert_eq!(reason, "unavailable", "{told}");
    }
}

#[test]
fn an_agent_sees_no_account_that_was_removed() {
    let raw = "u-secret:ws-9";
    let d = daemon("removed", raw);
    let id = d.id(raw);
    let shown = codex_row(&d.listed(Tier::App, "others"));
    assert_eq!(shown["account"]["id"], id);
    assert!(!shown.to_string().contains(raw), "{shown}");
    let _bound = bind_identity(Some(agent_of(&d.acme)));
    let text = d.listed(Tier::Agent, "all").to_string();
    assert!(!text.contains(&id), "{text}");
    assert!(!text.contains(raw), "{text}");
}
