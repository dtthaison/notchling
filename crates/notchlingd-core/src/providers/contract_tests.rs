use crate::accounts_claude::ClaudeCodeProvider;
use crate::accounts_ops::AccountsOps;
use crate::accounts_ops_tests::{profile, slot, world, Dir, World, ID1, ID2};
use crate::acting_ops_tests::{app, FakeRoom};
use crate::limits_sources::ClaudeLimits;
use crate::op_group::OpGroup;
use crate::providers_gate::Gated;
use crate::providers_ops::ProvidersOps;
use crate::providers_ops_tests::codex_login;
use crate::switches::{SwitchFlag, ACCOUNTS, ACCOUNTS_OFF};
use notchling_engine::accounts::antigravity::login::encode_keyring;
use notchling_engine::accounts::antigravity::store::{LIVE_ACCOUNT, LIVE_SERVICE, SERVICE};
use notchling_engine::accounts::antigravity::{
    AntigravityDeps, AntigravityPaths, AntigravityStore,
};
use notchling_engine::accounts::claude::{LIVE_SERVICE as CLAUDE_LIVE, SAVED_SERVICE};
use notchling_engine::accounts::codex::store::SERVICE as CODEX_SERVICE;
use notchling_engine::accounts::codex::{CodexDeps, CodexPaths, CodexStore};
use notchling_engine::accounts::desktop::store::BUNDLE_ID;
use notchling_engine::accounts::desktop::{ClaudeName, DesktopDeps, DesktopPaths, DesktopStore};
use notchling_engine::accounts::fake::{MemoryKeychain, ScriptedHttp};
use notchling_engine::accounts::generic_password::{
    FakeKeychain, Keychain, KeychainError as PasswordError,
};
use notchling_engine::accounts::http::PROFILE_URL;
use notchling_engine::accounts::keychain::{KeychainError, SecurityOutput, SecurityRunner};
use notchling_engine::accounts::procs::{FakeApps, FakeProcs};
use notchling_engine::limits::renew::LoginRenewer;
use notchling_engine::providers::{
    AccountProvider, AddProgress, FakeHttp, ProviderRegistry, SwitchWhy,
};
use notchling_local_api::ops;
use serde_json::{json, Value};
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

const TOOLS: [&str; 4] = ["claude", "desktop", "codex", "antigravity"];
const SECRETS: [&str; 9] = [
    "test-access",
    "test-refresh",
    "claudeAiOauth",
    "REFRESH-SECRET",
    "eyJhbGciOiJSUzI1NiJ9",
    "agy-access",
    "AGY-REFRESH",
    "go-keyring-base64",
    "cookie-secret",
];

#[derive(Default)]
struct Gate {
    closed: Mutex<bool>,
    opened: Condvar,
    waiting: AtomicBool,
}

impl Gate {
    fn pass(&self) {
        let mut closed = self.closed.lock().unwrap();
        while *closed {
            self.waiting.store(true, Ordering::SeqCst);
            closed = self.opened.wait(closed).unwrap();
        }
    }

    fn set(&self, closed: bool) {
        *self.closed.lock().unwrap() = closed;
        self.opened.notify_all();
    }
}

#[derive(Default)]
struct Runner {
    inner: MemoryKeychain,
    gate: Arc<Gate>,
    fail_writes: AtomicBool,
    fail_deletes: AtomicBool,
}

impl SecurityRunner for Runner {
    fn run(&self, args: &[String], stdin: Option<&[u8]>) -> Result<SecurityOutput, KeychainError> {
        self.gate.pass();
        let line = stdin.map(String::from_utf8_lossy).unwrap_or_default();
        let refused = || Err(KeychainError::Run("refused".into()));
        if self.fail_writes.load(Ordering::SeqCst) && line.contains(CLAUDE_LIVE) {
            return refused();
        }
        if self.fail_deletes.load(Ordering::SeqCst)
            && args.iter().any(|a| a == "delete-generic-password")
        {
            return refused();
        }
        self.inner.run(args, stdin)
    }
}

struct Held {
    inner: Arc<FakeKeychain>,
    gate: Arc<Gate>,
}

impl Keychain for Held {
    fn read(&self, service: &str, account: &str) -> Option<String> {
        self.gate.pass();
        self.inner.read(service, account)
    }

    fn read_checked(&self, service: &str, account: &str) -> Result<Option<String>, PasswordError> {
        self.gate.pass();
        self.inner.read_checked(service, account)
    }

    fn write(&self, service: &str, account: &str, value: &str) -> Result<(), PasswordError> {
        self.gate.pass();
        self.inner.write(service, account, value)
    }

    fn delete(&self, service: &str, account: &str) -> Result<(), PasswordError> {
        self.gate.pass();
        self.inner.delete(service, account)
    }
}

#[derive(Default)]
struct Renews(AtomicUsize);

impl LoginRenewer for Renews {
    fn busy(&self, _config_dir: Option<&str>) -> bool {
        false
    }

    fn renew(&self, _config_dir: Option<&str>) -> Result<(), String> {
        self.0.fetch_add(1, Ordering::SeqCst);
        Ok(())
    }
}

fn folder(tag: &str) -> Dir {
    let root = std::env::temp_dir().join(format!("nl-contract-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).unwrap();
    Dir(root)
}

struct Claude {
    ops: Arc<AccountsOps>,
    room: Arc<FakeRoom>,
    sink: Arc<notchling_events::MemorySink>,
}

struct Tool {
    provider: Arc<dyn AccountProvider>,
    flag: Arc<SwitchFlag>,
    active: String,
    other: String,
    gate: Arc<Gate>,
    reached: Box<dyn Fn() -> usize>,
    kept: Box<dyn Fn() -> Vec<String>>,
    break_switch: Box<dyn Fn()>,
    break_remove: Box<dyn Fn()>,
    claude: Option<Claude>,
    _folder: Dir,
}

fn text(path: &Path) -> String {
    std::fs::read_to_string(path).unwrap_or_default()
}

fn claude(tag: &str) -> Tool {
    let chain = Arc::new(Runner::default());
    let http = Arc::new(ScriptedHttp::new());
    let World {
        d,
        flag,
        room,
        ops,
        sink,
    } = world(
        &format!("contract-{tag}"),
        true,
        chain.clone(),
        http.clone(),
    );
    let config = d.0.join("home/.claude.json");
    std::fs::write(
        &config,
        "{\"oauthAccount\": {\"accountUuid\": \"a1a1\", \"organizationUuid\": \"0101\", \"emailAddress\": \"one@example.com\"}}",
    )
    .unwrap();
    chain.inner.put(
        CLAUDE_LIVE,
        "me",
        r#"{"claudeAiOauth":{"accessToken":"test-access-1","refreshToken":"test-refresh-1"}}"#,
    );
    chain
        .inner
        .put(SAVED_SERVICE, ID2, &slot(ID2, "two@example.com", "2"));
    std::fs::create_dir_all(d.0.join("data/daemon")).unwrap();
    std::fs::write(
        d.0.join("data/daemon/accounts.json"),
        format!(r#"[{{"id":"{ID2}","email":"two@example.com","plan":"Pro"}}]"#),
    )
    .unwrap();
    http.answer(PROFILE_URL, 200, &profile(ID1, "one@example.com"));
    let ops = Arc::new(ops);
    ops.store().sync().unwrap();
    let renews = Arc::new(Renews::default());
    let limits =
        Arc::new(ClaudeLimits::new(flag.clone(), ops.store()).with_renewer(renews.clone()));
    let provider = Arc::new(ClaudeCodeProvider::new(ops.clone(), limits));
    let reached = {
        let (chain, http) = (chain.clone(), http.clone());
        move || chain.inner.calls().len() + http.seen().len() + renews.0.load(Ordering::SeqCst)
    };
    let kept = {
        let chain = chain.clone();
        move || {
            vec![
                format!("{:?}", chain.inner.names()),
                format!("{:?}", chain.inner.get(CLAUDE_LIVE, "me")),
                format!("{:?}", chain.inner.get(SAVED_SERVICE, ID2)),
                text(&config),
            ]
        }
    };
    let (writes, deletes) = (chain.clone(), chain.clone());
    Tool {
        provider,
        flag,
        active: ID1.into(),
        other: ID2.into(),
        gate: chain.gate.clone(),
        reached: Box::new(reached),
        kept: Box::new(kept),
        break_switch: Box::new(move || writes.fail_writes.store(true, Ordering::SeqCst)),
        break_remove: Box::new(move || deletes.fail_deletes.store(true, Ordering::SeqCst)),
        claude: Some(Claude { ops, room, sink }),
        _folder: d,
    }
}

fn clock() -> Arc<dyn Fn() -> f64 + Send + Sync> {
    Arc::new(|| 1_000_000.0)
}

fn codex(tag: &str) -> Tool {
    let root = folder(&format!("codex-{tag}"));
    let home = root.0.join("codex");
    std::fs::create_dir_all(&home).unwrap();
    let flag = SwitchFlag::in_memory(ACCOUNTS, ACCOUNTS_OFF, true);
    let gate = Arc::new(Gate::default());
    let keychain = Arc::new(FakeKeychain::new());
    let http = Arc::new(FakeHttp::new());
    let procs = Arc::new(FakeProcs::new().binary("codex", &root.0.join("fake-codex")));
    let apps = Arc::new(FakeApps::new());
    let held = Arc::new(Held {
        inner: keychain.clone(),
        gate: gate.clone(),
    });
    let store = Arc::new(CodexStore::new(
        CodexDeps {
            keychain: Gated::new(&flag, held),
            http: Gated::new(&flag, http.clone()),
            procs: Gated::new(&flag, procs.clone()),
            apps: Gated::new(&flag, apps.clone()),
            clock: clock(),
        },
        CodexPaths {
            home: home.clone(),
            state_dir: root.0.join("state"),
            data_dir: root.0.clone(),
        },
    ));
    let auth = home.join("auth.json");
    for (email, user) in [("b@example.com", "u2"), ("a@example.com", "u1")] {
        std::fs::write(&auth, codex_login(email, user, "w1")).unwrap();
        store.sync(false);
    }
    let reached = {
        let (keychain, http, procs, apps) = (keychain.clone(), http, procs, apps);
        move || keychain.calls().len() + http.calls() + procs.calls().len() + apps.events().len()
    };
    let kept = {
        let keychain = keychain.clone();
        move || {
            let saved = |id| format!("{:?}", keychain.get(CODEX_SERVICE, id));
            vec![text(&auth), saved("u1:w1"), saved("u2:w1")]
        }
    };
    let (reads, deletes) = (keychain.clone(), keychain);
    Tool {
        provider: store,
        flag,
        active: "u1:w1".into(),
        other: "u2:w1".into(),
        gate,
        reached: Box::new(reached),
        kept: Box::new(kept),
        break_switch: Box::new(move || reads.fail_reads(true)),
        break_remove: Box::new(move || deletes.fail_deletes(true)),
        claude: None,
        _folder: root,
    }
}

fn agy_login(who: &str) -> String {
    json!({
        "token": {"access_token": format!("agy-access-{who}"),
            "refresh_token": format!("AGY-REFRESH-{who}")},
        "auth_method": "keyring",
        "id_token_email": format!("{who}@example.com"),
    })
    .to_string()
}

fn antigravity(tag: &str) -> Tool {
    let root = folder(&format!("agy-{tag}"));
    std::fs::create_dir_all(root.0.join("gemini")).unwrap();
    let flag = SwitchFlag::in_memory(ACCOUNTS, ACCOUNTS_OFF, true);
    let gate = Arc::new(Gate::default());
    let keychain = Arc::new(FakeKeychain::new());
    let http = Arc::new(FakeHttp::new());
    let procs = Arc::new(FakeProcs::new());
    let apps = Arc::new(FakeApps::new());
    let held = Arc::new(Held {
        inner: keychain.clone(),
        gate: gate.clone(),
    });
    let store = Arc::new(AntigravityStore::new(
        AntigravityDeps {
            keychain: Gated::new(&flag, held),
            http: Gated::new(&flag, http.clone()),
            procs: Gated::new(&flag, procs.clone()),
            apps: Gated::new(&flag, apps.clone()),
            clock: clock(),
        },
        AntigravityPaths {
            token_file: root.0.join("gemini/jetski-standalone-oauth-token"),
            hub_dir: root.0.join("gemini/antigravity/daemon"),
            apps_dir: root.0.join("Applications"),
            state_dir: root.0.join("state"),
            data_dir: root.0.clone(),
        },
    ));
    for who in ["b", "a"] {
        keychain
            .write(LIVE_SERVICE, LIVE_ACCOUNT, &encode_keyring(&agy_login(who)))
            .unwrap();
        store.sync(false);
    }
    let reached = {
        let (keychain, http, procs, apps) = (keychain.clone(), http, procs, apps);
        move || keychain.calls().len() + http.calls() + procs.calls().len() + apps.events().len()
    };
    let kept = {
        let keychain = keychain.clone();
        move || {
            let saved = |id| format!("{:?}", keychain.get(SERVICE, id));
            vec![
                format!("{:?}", keychain.get(LIVE_SERVICE, LIVE_ACCOUNT)),
                saved("email:a@example.com"),
                saved("email:b@example.com"),
            ]
        }
    };
    let (writes, deletes) = (keychain.clone(), keychain);
    Tool {
        provider: store,
        flag,
        active: "email:a@example.com".into(),
        other: "email:b@example.com".into(),
        gate,
        reached: Box::new(reached),
        kept: Box::new(kept),
        break_switch: Box::new(move || writes.fail_writes()),
        break_remove: Box::new(move || deletes.fail_deletes(true)),
        claude: None,
        _folder: root,
    }
}

fn desktop(tag: &str) -> Tool {
    let root = folder(&format!("desktop-{tag}"));
    let claude_dir = root.0.join("Claude");
    std::fs::create_dir_all(&claude_dir).unwrap();
    let flag = SwitchFlag::in_memory(ACCOUNTS, ACCOUNTS_OFF, true);
    let gate = Arc::new(Gate::default());
    let apps = Arc::new(FakeApps::new().running(BUNDLE_ID));
    let quitting = gate.clone();
    apps.when_quitting(move |_| quitting.pass());
    let store = Arc::new(DesktopStore::new(
        DesktopDeps {
            apps: Gated::new(&flag, apps.clone()),
            claude_accounts: Arc::new(|| {
                ["a", "b"]
                    .map(|who| ClaudeName {
                        id: format!("uuid-{who}:org"),
                        email: format!("{who}@example.com"),
                    })
                    .to_vec()
            }),
        },
        DesktopPaths {
            claude_dir: claude_dir.clone(),
            store_dir: root.0.join("ours"),
            apps_dir: root.0.join("Applications"),
        },
    ));
    let cookies = notchling_engine::accounts::desktop::files::cookies(&claude_dir);
    let config = claude_dir.join("config.json");
    for who in ["b", "a"] {
        std::fs::write(&cookies, format!("cookie-secret-{who}")).unwrap();
        std::fs::write(
            &config,
            format!(r#"{{"lastKnownAccountUuid":"uuid-{who}"}}"#),
        )
        .unwrap();
        store.sync(false);
    }
    let theirs = root.0.join("ours/uuid-b.cookies");
    let reached = {
        let apps = apps.clone();
        move || apps.events().len()
    };
    let kept = {
        let theirs = theirs.clone();
        move || {
            let named: Value = serde_json::from_str(&text(&config)).unwrap_or_default();
            vec![
                text(&cookies),
                named["lastKnownAccountUuid"].to_string(),
                text(&theirs),
            ]
        }
    };
    let (gone, stuck) = (theirs.clone(), theirs);
    Tool {
        provider: store,
        flag,
        active: "uuid-a".into(),
        other: "uuid-b".into(),
        gate,
        reached: Box::new(reached),
        kept: Box::new(kept),
        break_switch: Box::new(move || std::fs::remove_file(&gone).unwrap()),
        break_remove: Box::new(move || {
            let _ = std::fs::remove_file(&stuck);
            std::fs::create_dir_all(stuck.join("held")).unwrap();
        }),
        claude: None,
        _folder: root,
    }
}

fn tool(name: &str, tag: &str) -> Tool {
    let make: [fn(&str) -> Tool; 4] = [claude, desktop, codex, antigravity];
    let at = TOOLS.iter().position(|t| *t == name).unwrap();
    make[at](tag)
}

fn ids(provider: &dyn AccountProvider) -> Vec<String> {
    let mut ids: Vec<String> = provider
        .state()
        .accounts
        .into_iter()
        .map(|a| a.id)
        .collect();
    ids.sort();
    ids
}

pub(crate) fn every_method(p: &dyn AccountProvider, active: &str, other: &str) -> String {
    let mut out = vec![format!(
        "{:?} {} {:?} {}",
        p.id(),
        p.title(),
        p.capabilities().names(),
        p.is_available()
    )];
    p.sync(false);
    p.sync(true);
    p.follow_up();
    out.push(format!("{:?}", p.state()));
    for id in [active, other] {
        out.push(format!(
            "{:?} {:?} {:?} {:?} {:?} {:?}",
            p.usage_report(id),
            p.standing(id),
            p.limits_note(id),
            p.switch_confirmation(id),
            p.refresh_check(id),
            p.refresh_inactive(id),
        ));
    }
    out.push(format!(
        "{:?} {:?}",
        p.logged_as().map(|t| t.name()),
        p.add_confirmation()
    ));
    out.push(format!("{:?}", p.switch_to(other)));
    out.push(format!(
        "{:?}",
        p.switch_for(other, &SwitchWhy::limit(None, None))
    ));
    out.push(format!("{:?}", p.begin_add()));
    out.push(format!("{:?}", p.poll_add()));
    p.cancel_add();
    out.push(format!("{:?}", p.poll_add()));
    out.push(format!("{:?} {:?}", p.abandon_add(), p.added_account()));
    p.stop_refresh();
    out.push(format!("{:?}", p.remove(other)));
    out.push(p.switch_failure_title().to_string());
    out.join("\n")
}

fn no_secrets(what: &str, text: &str) {
    for secret in SECRETS {
        assert!(!text.contains(secret), "{what}: {secret} in {text}");
    }
}

fn until(what: &str, mut done: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(5);
    while !done() {
        assert!(Instant::now() < deadline, "never: {what}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn every_tool_is_seeded_with_two_accounts_and_one_in_use() {
    for name in TOOLS {
        let t = tool(name, "seeded");
        let mut both = vec![t.active.clone(), t.other.clone()];
        both.sort();
        assert_eq!(ids(t.provider.as_ref()), both, "{name}");
        assert_eq!(t.provider.state().active_id, Some(t.active), "{name}");
    }
}

#[test]
fn with_accounts_off_no_method_reaches_the_keychain_the_network_or_a_process() {
    for name in TOOLS {
        let t = tool(name, "off");
        t.flag.set(false);
        let before = (t.reached)();
        every_method(t.provider.as_ref(), &t.active, &t.other);
        assert!(t.provider.switch_to(&t.other).is_err(), "{name}");
        assert!(t.provider.begin_add().is_err(), "{name}");
        assert_eq!((t.reached)(), before, "{name}");
        assert!(!t.provider.state().adding, "{name}");
    }
}

#[test]
fn the_state_is_read_while_a_switch_waits() {
    for name in TOOLS {
        let t = tool(name, "waits");
        t.gate.set(true);
        std::thread::scope(|scope| {
            let switching = scope.spawn(|| t.provider.switch_to(&t.other));
            until(name, || t.gate.waiting.load(Ordering::SeqCst));
            let (tx, rx) = std::sync::mpsc::channel();
            let provider = t.provider.clone();
            scope.spawn(move || {
                let _ = tx.send(provider.state());
            });
            let state = rx.recv_timeout(Duration::from_secs(2));
            t.gate.set(false);
            let state = state.unwrap_or_else(|_| panic!("{name}: the state waited"));
            assert_eq!(
                state.active_id.as_deref(),
                Some(t.active.as_str()),
                "{name}"
            );
            assert!(state.busy, "{name}");
            assert_eq!(switching.join().unwrap(), Ok(()), "{name}");
        });
        let after = t.provider.state();
        assert_eq!(after.active_id, Some(t.other.clone()), "{name}");
        assert!(!after.busy, "{name}");
    }
}

#[test]
fn a_failed_switch_leaves_the_account_in_use_and_the_login_as_they_were() {
    for name in TOOLS {
        let t = tool(name, "fails");
        (t.break_switch)();
        let before = (t.kept)();
        let error = t.provider.switch_to(&t.other).unwrap_err();
        no_secrets(name, error.message());
        assert_eq!(
            t.provider.state().active_id,
            Some(t.active.clone()),
            "{name}"
        );
        assert_eq!((t.kept)(), before, "{name}");
    }
}

#[test]
fn a_cancelled_add_leaves_nothing_behind() {
    for name in TOOLS {
        let t = tool(name, "cancel");
        let p = t.provider.as_ref();
        let (kept, listed) = ((t.kept)(), ids(p));
        p.begin_add().unwrap_or_else(|e| panic!("{name}: {e}"));
        assert!(p.state().adding, "{name}");
        p.cancel_add();
        let mut last = p.poll_add();
        until(name, || {
            if matches!(last, AddProgress::Waiting { .. }) {
                last = p.poll_add();
                return false;
            }
            true
        });
        assert!(
            matches!(last, AddProgress::Cancelled | AddProgress::Idle),
            "{name}: {last:?}"
        );
        p.abandon_add();
        assert_eq!(p.poll_add(), AddProgress::Idle, "{name}");
        assert_eq!(p.added_account(), Some(None), "{name}");
        let state = p.state();
        assert!(!state.adding && !state.busy, "{name}");
        assert_eq!(state.sign_in_url, None, "{name}");
        assert_eq!(state.active_id, Some(t.active.clone()), "{name}");
        assert_eq!(ids(p), listed, "{name}");
        assert_eq!((t.kept)(), kept, "{name}");
    }
}

#[test]
fn a_failed_remove_keeps_the_row() {
    for name in TOOLS {
        let t = tool(name, "keeps");
        (t.break_remove)();
        let listed = ids(t.provider.as_ref());
        let error = t.provider.remove(&t.other).unwrap_err();
        no_secrets(name, error.message());
        assert_eq!(ids(t.provider.as_ref()), listed, "{name}");
    }
}

#[test]
fn the_account_in_use_is_removed_and_comes_back_with_a_login_that_reads() {
    for name in TOOLS {
        let t = tool(name, "in-use");
        let p = t.provider.as_ref();
        p.remove(&t.active)
            .unwrap_or_else(|e| panic!("{name}: {e}"));
        p.sync(false);
        let row = p
            .state()
            .accounts
            .into_iter()
            .find(|a| a.id == t.active)
            .unwrap_or_else(|| panic!("{name}: the row is gone"));
        assert!(row.switchable && !row.needs_login, "{name}");
        assert_eq!(p.switch_to(&t.other), Ok(()), "{name}");
        assert_eq!(p.switch_to(&t.active), Ok(()), "{name}");
        assert_eq!(p.state().active_id, Some(t.active.clone()), "{name}");
    }
}

#[test]
fn no_reply_event_or_error_holds_a_token_or_a_login() {
    for name in TOOLS {
        let t = tool(name, "secrets");
        no_secrets(
            name,
            &every_method(t.provider.as_ref(), &t.active, &t.other),
        );

        let t = tool(name, "secrets-ops");
        (t.break_switch)();
        (t.break_remove)();
        let mut said = vec![];
        match &t.claude {
            Some(claude) => {
                for (op, args) in [
                    (ops::ACCOUNTS_SWITCH, json!({"id": t.other})),
                    (ops::ACCOUNTS_REMOVE, json!({"id": t.other})),
                    (ops::ACCOUNTS_LIST, json!({"sync": true})),
                ] {
                    said.push(format!("{:?}", claude.ops.call(&app(), op, &args)));
                }
                said.push(format!("{:?}", claude.room.events.lock().unwrap()));
                said.push(format!("{:?}", claude.sink.events()));
            }
            None => {
                let room = Arc::new(FakeRoom::default());
                let mut registry = ProviderRegistry::new();
                registry.register(t.provider.clone());
                let providers = ProvidersOps::new(t.flag.clone(), registry, room.clone());
                let id = t.provider.id();
                let args = json!({"provider": id.as_str(), "id": t.other, "confirm": true});
                for op in [
                    ops::PROVIDERS_SWITCH,
                    ops::PROVIDERS_REMOVE,
                    ops::PROVIDERS_USAGE,
                    ops::PROVIDERS_LIST,
                ] {
                    said.push(format!("{:?}", providers.call(op, &args)));
                }
                said.push(format!("{:?}", room.events.lock().unwrap()));
            }
        }
        no_secrets(name, &said.join("\n"));
    }
}

#[test]
fn registering_claude_code_changes_nothing_on_the_providers_wire() {
    let claude = claude("registered");
    let others = [
        desktop("registered"),
        codex("registered"),
        antigravity("registered"),
    ];
    let mut registry = ProviderRegistry::new();
    for t in &others {
        registry.register(t.provider.clone());
    }
    registry.register_unlisted(claude.provider.clone());
    let flag = SwitchFlag::in_memory(ACCOUNTS, ACCOUNTS_OFF, true);
    let providers = ProvidersOps::new(flag, registry, Arc::new(FakeRoom::default()));
    let listed = |value: &Value| -> Vec<String> {
        value["providers"]
            .as_array()
            .unwrap()
            .iter()
            .map(|p| p["id"].as_str().unwrap().to_string())
            .collect()
    };
    let before = (claude.reached)();
    let list = providers.call(ops::PROVIDERS_LIST, &json!({})).unwrap();
    assert_eq!(listed(&list), ["claudeDesktop", "codex", "antigravity"]);
    assert_eq!(providers.states().len(), 3);
    assert_eq!(
        (claude.reached)(),
        before,
        "a provider list reads nothing of Claude Code's"
    );
    assert!(providers.known("claudeCode").is_some());
    assert!(providers
        .call(ops::PROVIDERS_USAGE, &json!({"provider": "claudeCode"}))
        .is_err());
}
