use super::login::{decode_keyring, encode_keyring, fake_email_login, fake_login};
use super::store::{
    AntigravityDeps, AntigravityPaths, AntigravityStore, BUNDLE_IDS, LIVE_ACCOUNT, LIVE_SERVICE,
    SERVICE,
};
use crate::accounts::book::{self, Saved};
use crate::accounts::generic_password::{FakeKeychain, Keychain};
use crate::accounts::procs::{FakeApps, FakeProcs};
use crate::docfile::DocFile;
use crate::providers::{AccountProvider, AddProgress, FakeHttp};
use std::path::PathBuf;
use std::sync::Arc;

pub(super) struct Rig {
    pub(super) root: PathBuf,
    pub(super) keychain: Arc<FakeKeychain>,
    pub(super) http: Arc<FakeHttp>,
    pub(super) apps: Arc<FakeApps>,
    pub(super) store: AntigravityStore,
    pub(super) now: Arc<std::sync::Mutex<f64>>,
}

impl Rig {
    pub(super) fn new(tag: &str, apps: FakeApps) -> Rig {
        Rig::with_procs(tag, FakeProcs::new(), apps)
    }

    pub(super) fn with_procs(tag: &str, procs: FakeProcs, apps: FakeApps) -> Rig {
        Rig::seeded(tag, procs, apps, &[])
    }

    pub(super) fn seeded(tag: &str, procs: FakeProcs, apps: FakeApps, book: &[Saved]) -> Rig {
        let root = std::env::temp_dir().join(format!("nl-agy-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("gemini")).unwrap();
        if !book.is_empty() {
            let file = DocFile::new(
                &root,
                book::ANTIGRAVITY_DOC,
                root.join("state/antigravity.json"),
            );
            assert!(book::write_accounts(&file, book));
        }
        let keychain = Arc::new(FakeKeychain::new());
        let (http, apps) = (Arc::new(FakeHttp::new()), Arc::new(apps));
        let now = Arc::new(std::sync::Mutex::new(100.0));
        let clock_now = now.clone();
        let store = AntigravityStore::new(
            AntigravityDeps {
                keychain: keychain.clone(),
                http: http.clone(),
                procs: Arc::new(procs),
                apps: apps.clone(),
                clock: Arc::new(move || *clock_now.lock().unwrap()),
            },
            AntigravityPaths {
                token_file: root.join("gemini/jetski-standalone-oauth-token"),
                hub_dir: root.join("gemini/antigravity/daemon"),
                apps_dir: root.join("Applications"),
                state_dir: root.join("state"),
                data_dir: root.clone(),
            },
        );
        Rig {
            root,
            keychain,
            http,
            apps,
            store,
            now,
        }
    }

    pub(super) fn at(&self, t: f64) {
        *self.now.lock().unwrap() = t;
    }

    fn token_file(&self) -> PathBuf {
        self.root.join("gemini/jetski-standalone-oauth-token")
    }

    pub(super) fn set_live(&self, login: &str) {
        self.keychain
            .write(LIVE_SERVICE, LIVE_ACCOUNT, &encode_keyring(login))
            .unwrap();
    }

    pub(super) fn live(&self) -> Option<String> {
        self.keychain
            .get(LIVE_SERVICE, LIVE_ACCOUNT)
            .and_then(|v| decode_keyring(&v))
    }

    pub(super) fn save(&self, id: &str, login: &str) {
        assert_eq!(self.keychain.write(SERVICE, id, login), Ok(()));
    }
}

impl Drop for Rig {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

#[test]
fn sync_saves_the_live_login_under_its_account() {
    let rig = Rig::new("sync", FakeApps::new());
    let login = fake_login("1234", "a@example.com", "t1");
    rig.set_live(&login);
    rig.store.sync(false);
    assert_eq!(
        rig.keychain.get(SERVICE, "1234").as_deref(),
        Some(login.as_str())
    );
    let state = rig.store.state();
    assert_eq!(state.active_id.as_deref(), Some("1234"));
    assert_eq!(state.accounts[0].email, "a@example.com");
    let writes = rig
        .keychain
        .calls()
        .iter()
        .filter(|c| c.starts_with("write"))
        .count();
    rig.store.sync(false);
    assert_eq!(
        rig.keychain
            .calls()
            .iter()
            .filter(|c| c.starts_with("write"))
            .count(),
        writes
    );
}

#[test]
fn the_email_only_format_joins_the_saved_account_with_that_email() {
    let rig = Rig::new("email", FakeApps::new());
    rig.set_live(&fake_login("1234", "A@example.com", "t1"));
    rig.store.sync(false);
    rig.set_live(&fake_email_login("a@EXAMPLE.com", "t2"));
    rig.store.sync(false);
    let state = rig.store.state();
    assert_eq!(state.accounts.len(), 1, "no second row for the same person");
    assert_eq!(state.active_id.as_deref(), Some("1234"));
    rig.set_live(&fake_email_login("new@example.com", "t3"));
    rig.store.sync(false);
    assert_eq!(
        rig.store.state().active_id.as_deref(),
        Some("email:new@example.com")
    );
}

#[test]
fn the_file_mirror_is_read_when_the_item_is_missing() {
    let rig = Rig::new("mirror", FakeApps::new());
    std::fs::write(rig.token_file(), fake_login("77", "m@example.com", "t")).unwrap();
    rig.store.sync(false);
    assert_eq!(rig.store.state().active_id.as_deref(), Some("77"));
}

#[test]
fn a_switch_quits_first_then_sets_the_item_and_the_mirror_then_reopens() {
    let rig = Rig::new(
        "switch",
        FakeApps::new()
            .running(BUNDLE_IDS[0])
            .running(BUNDLE_IDS[1]),
    );
    let a = fake_login("1", "a@example.com", "ta");
    let b = fake_login("2", "b@example.com", "tb");
    rig.set_live(&a);
    rig.save("2", &b);
    let seen = Arc::new(std::sync::Mutex::new(vec![]));
    let (kc, s2) = (rig.keychain.clone(), seen.clone());
    rig.apps.when_quitting(move |_| {
        s2.lock().unwrap().push(
            kc.get(LIVE_SERVICE, LIVE_ACCOUNT)
                .and_then(|v| decode_keyring(&v)),
        );
    });
    rig.store.switch_to("2").unwrap();
    for at_quit in seen.lock().unwrap().iter() {
        assert_eq!(
            at_quit.as_deref(),
            Some(a.as_str()),
            "the login was still the old one when the apps quit"
        );
    }
    assert_eq!(rig.live().as_deref(), Some(b.as_str()));
    assert_eq!(
        std::fs::read_to_string(rig.token_file()).unwrap(),
        b,
        "the mirror is set too"
    );
    assert_eq!(rig.keychain.get(SERVICE, "1").as_deref(), Some(a.as_str()));
    let events: Vec<_> = rig
        .apps
        .events()
        .into_iter()
        .filter(|e| !e.starts_with("is_running"))
        .collect();
    assert_eq!(
        events,
        vec![
            format!("quit {}", BUNDLE_IDS[0]),
            format!("quit {}", BUNDLE_IDS[1]),
            format!("open {}", BUNDLE_IDS[0]),
            format!("open {}", BUNDLE_IDS[1]),
        ]
    );
    assert_eq!(rig.store.state().active_id.as_deref(), Some("2"));
}

#[test]
fn the_login_item_is_updated_in_place_and_never_deleted_by_a_switch() {
    let rig = Rig::new("inplace", FakeApps::new());
    rig.set_live(&fake_login("1", "a@example.com", "ta"));
    rig.save("2", &fake_login("2", "b@example.com", "tb"));
    rig.store.switch_to("2").unwrap();
    let calls = rig.keychain.calls();
    assert!(!calls
        .iter()
        .any(|c| c == &format!("delete {LIVE_SERVICE}/{LIVE_ACCOUNT}")));
    assert!(calls.contains(&format!("write {LIVE_SERVICE}/{LIVE_ACCOUNT}")));
}

#[test]
fn an_email_only_login_drops_the_stale_mirror_instead_of_writing_it() {
    let rig = Rig::new("nomirror", FakeApps::new());
    rig.set_live(&fake_login("1", "a@example.com", "ta"));
    std::fs::write(rig.token_file(), "old mirror").unwrap();
    rig.save("e", &fake_email_login("e@example.com", "te"));
    rig.store.switch_to("e").unwrap();
    assert!(!rig.token_file().exists());
    assert!(rig.live().unwrap().contains("id_token_email"));
}

#[test]
fn an_app_that_will_not_quit_changes_nothing_and_reopens_what_it_closed() {
    let rig = Rig::new(
        "stubborn",
        FakeApps::new()
            .running(BUNDLE_IDS[0])
            .running(BUNDLE_IDS[1])
            .stubborn(BUNDLE_IDS[1]),
    );
    let a = fake_login("1", "a@example.com", "ta");
    rig.set_live(&a);
    rig.save("2", &fake_login("2", "b@example.com", "tb"));
    let err = rig.store.switch_to("2").unwrap_err();
    assert!(err.message().contains("didn't quit"));
    assert_eq!(rig.live().as_deref(), Some(a.as_str()));
    assert!(rig
        .apps
        .events()
        .contains(&format!("open {}", BUNDLE_IDS[0])));
    assert!(!rig.store.state().busy);
}

#[test]
fn a_switch_to_the_account_in_use_changes_nothing() {
    let rig = Rig::new("same", FakeApps::new().running(BUNDLE_IDS[0]));
    rig.set_live(&fake_login("1", "a@example.com", "ta"));
    rig.store.switch_to("1").unwrap();
    assert!(!rig.apps.events().iter().any(|e| e.starts_with("quit")));
}

#[test]
fn a_switch_to_an_unsaved_account_says_so_and_quits_nothing() {
    let rig = Rig::new("unsaved", FakeApps::new().running(BUNDLE_IDS[0]));
    rig.set_live(&fake_login("1", "a@example.com", "ta"));
    let err = rig.store.switch_to("9").unwrap_err();
    assert!(err.message().contains("no saved login"));
    assert!(!rig.apps.events().iter().any(|e| e.starts_with("quit")));
}

#[test]
fn add_account_saves_the_current_login_deletes_the_item_and_waits_for_the_next() {
    let rig = Rig::new("add", FakeApps::new().running(BUNDLE_IDS[0]));
    let a = fake_login("1", "a@example.com", "ta");
    rig.set_live(&a);
    std::fs::write(rig.token_file(), &a).unwrap();
    rig.store.begin_add().unwrap();
    assert_eq!(
        rig.keychain.get(SERVICE, "1").as_deref(),
        Some(a.as_str()),
        "kept before it goes"
    );
    assert!(
        rig.live().is_none(),
        "the item is deleted so Antigravity starts at its sign-in screen"
    );
    assert!(!rig.token_file().exists());
    let state = rig.store.state();
    assert!(state.adding && state.active_id.is_none());
    assert_eq!(
        rig.store.poll_add(),
        AddProgress::Waiting { sign_in_url: None }
    );
    rig.set_live(&fake_login("2", "b@example.com", "tb"));
    assert_eq!(rig.store.poll_add(), AddProgress::Done);
    let state = rig.store.state();
    assert_eq!(state.active_id.as_deref(), Some("2"));
    assert_eq!(state.accounts.len(), 2);
    assert!(!state.adding);
    assert_eq!(rig.store.poll_add(), AddProgress::Idle);
}

#[test]
fn add_account_refuses_when_the_current_login_cannot_be_kept() {
    let rig = Rig::new("addfail", FakeApps::new());
    let a = fake_login("1", "a@example.com", "ta");
    rig.set_live(&a);
    rig.keychain.fail_writes();
    let err = rig.store.begin_add().unwrap_err();
    assert!(err.message().contains("left in place"));
    assert_eq!(rig.live().as_deref(), Some(a.as_str()));
    assert!(!rig.apps.events().iter().any(|e| e.starts_with("quit")));
}

#[test]
fn cancelling_an_add_puts_the_previous_login_back() {
    let rig = Rig::new("cancel", FakeApps::new());
    let a = fake_login("1", "a@example.com", "ta");
    rig.set_live(&a);
    rig.store.begin_add().unwrap();
    rig.store.cancel_add();
    assert_eq!(rig.live().as_deref(), Some(a.as_str()));
    assert_eq!(rig.store.state().active_id.as_deref(), Some("1"));
    assert!(!rig.store.state().adding);
}

#[test]
fn limits_come_from_the_hub_file_when_the_server_has_no_token_in_its_arguments() {
    let procs = FakeProcs::new().answer(
        "/bin/ps -o command= -p 7001",
        "/Applications/Antigravity.app/Contents/Resources/bin/language_server --standalone --read_host_bridge_token_from_stdin\n",
    )
    .answer(
        "/usr/sbin/lsof -nP -a -p 7001 -iTCP -sTCP:LISTEN",
        "language_ 7001 me 12u IPv4 0x1 0t0 TCP 127.0.0.1:5000 (LISTEN)\n",
    );
    let rig = Rig::with_procs("hubfile", procs, FakeApps::new());
    let dir = rig.root.join("gemini/antigravity/daemon");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("hub_5001.json"),
        r#"{"pid":7001,"httpsPort":5000,"httpPort":5001,"lsVersion":"2.38.0","csrfToken":"fake-token"}"#,
    )
    .unwrap();
    rig.set_live(&fake_login("1", "a@example.com", "ta"));
    rig.http.ok(
        200,
        r#"{"userStatus":{"email":"a@example.com","userTier":{"name":"Antigravity Pro Quota"}}}"#,
    );
    rig.http.ok(200, r#"{"response":{"groups":[{"displayName":"Gemini Models","buckets":[{"window":"weekly","remainingFraction":0}]}]}}"#);
    rig.store.sync(false);
    let report = rig.store.usage_report("1").unwrap();
    assert_eq!(report.bars()[0].percent, 100.0);
    assert_eq!(report.fetched, 100.0);
    assert!(rig.http.requests()[0].url.contains(":5000/"));
}

#[test]
fn limits_come_from_the_local_server_for_the_active_account() {
    let procs = FakeProcs::new()
        .answer(
            "/usr/bin/pgrep -f bin/language_server --standalone",
            "4242\n",
        )
        .answer("/bin/ps -o command= -p 4242", "x --csrf_token tok\n")
        .answer(
            "/usr/sbin/lsof -nP -a -p 4242 -iTCP -sTCP:LISTEN",
            "l 4242 me 1u IPv4 0 0t0 TCP 127.0.0.1:5000 (LISTEN)\n",
        );
    let rig = Rig::with_procs("limits", procs, FakeApps::new());
    rig.set_live(&fake_login("1", "a@example.com", "ta"));
    rig.http.ok(
        200,
        r#"{"userStatus":{"email":"a@example.com","userTier":{"name":"Antigravity Pro Quota"}}}"#,
    );
    rig.http.ok(200, r#"{"response":{"groups":[{"displayName":"G","buckets":[{"window":"weekly","remainingFraction":0.5}]}]}}"#);
    rig.store.sync(false);
    let report = rig.store.usage_report("1").unwrap();
    assert_eq!(report.bars()[0].percent, 50.0);
    assert_eq!(rig.store.state().accounts[0].plan.as_deref(), Some("Pro"));
    assert!(rig
        .http
        .requests()
        .iter()
        .all(|r| r.url.starts_with("https://127.0.0.1:5000/")));
}

#[test]
fn removing_forgets_our_copy_and_leaves_antigravitys_item() {
    let rig = Rig::new("remove", FakeApps::new());
    rig.set_live(&fake_login("1", "a@example.com", "ta"));
    rig.store.sync(false);
    rig.keychain.fail_deletes(true);
    assert!(rig.store.remove("1").is_err());
    assert!(rig.keychain.get(SERVICE, "1").is_some());
    assert_eq!(rig.store.state().accounts.len(), 1);
    rig.keychain.fail_deletes(false);
    rig.store.remove("1").unwrap();
    assert!(rig.keychain.get(SERVICE, "1").is_none());
    assert!(rig.live().is_some());
    assert!(rig.store.state().accounts.is_empty());
}

fn newer_saved_login(rig: &Rig) -> String {
    rig.save("2", &fake_login("2", "b@example.com", "tb"));
    rig.set_live(&fake_login("1", "a@example.com", "ta"));
    rig.store.sync(false);
    let newer = fake_login("1", "a@example.com", "ta-newer");
    rig.save("1", &newer);
    newer
}

#[test]
fn removing_another_account_keeps_the_newer_saved_login() {
    let rig = Rig::new("remove-other-newer", FakeApps::new());
    let newer = newer_saved_login(&rig);
    rig.store.remove("2").unwrap();
    rig.store.sync(false);
    assert_eq!(rig.keychain.get(SERVICE, "1"), Some(newer));
}

#[test]
fn a_removal_that_fails_keeps_the_newer_saved_login() {
    let rig = Rig::new("remove-fails-newer", FakeApps::new());
    let newer = newer_saved_login(&rig);
    rig.keychain.fail_deletes(true);
    assert!(rig.store.remove("2").is_err());
    rig.store.sync(false);
    assert_eq!(rig.keychain.get(SERVICE, "1"), Some(newer));
}

#[test]
fn a_restart_confirmation_only_while_antigravity_runs() {
    let rig = Rig::new("confirm", FakeApps::new());
    assert!(rig.store.switch_confirmation("x").is_none());
    let rig2 = Rig::new("confirm2", FakeApps::new().running(BUNDLE_IDS[1]));
    assert_eq!(
        rig2.store.switch_confirmation("x").unwrap().title,
        "Restart Antigravity?"
    );
}

#[test]
fn an_automatic_switch_leaves_a_closed_antigravity_closed() {
    let rig = Rig::new("background", FakeApps::new());
    rig.set_live(&fake_login("1", "a@example.com", "ta"));
    rig.save("2", &fake_login("2", "b@example.com", "tb"));
    rig.store.switch_in_background("2").unwrap();
    assert!(rig.live().unwrap().contains("tb"));
    assert!(
        !rig.apps.events().iter().any(|e| e.starts_with("open ")),
        "{:?}",
        rig.apps.events()
    );
}

#[test]
fn idle_only_with_antigravity_closed_and_no_agy() {
    let ps = "/bin/zsh\n/Users/x/.local/bin/agy acp\n";
    assert!(crate::accounts::antigravity::store::agy_running(ps));
    assert!(crate::accounts::antigravity::store::agy_running(
        "agy --version"
    ));
    assert!(!crate::accounts::antigravity::store::agy_running(
        "/bin/zsh -c echo agy\n/usr/bin/agyle"
    ));
    let busy = Rig::with_procs(
        "idle-agy",
        FakeProcs::new().answer("/bin/ps -axo command=", ps),
        FakeApps::new(),
    );
    assert!(!busy.store.idle_for_auto_switch());
    let quiet = Rig::with_procs(
        "idle-none",
        FakeProcs::new().answer("/bin/ps -axo command=", "/bin/zsh\n"),
        FakeApps::new(),
    );
    assert!(quiet.store.idle_for_auto_switch());
    let open = Rig::with_procs(
        "idle-open",
        FakeProcs::new().answer("/bin/ps -axo command=", "/bin/zsh\n"),
        FakeApps::new().running(BUNDLE_IDS[0]),
    );
    assert!(!open.store.idle_for_auto_switch());
}

#[test]
fn the_limits_read_are_kept_through_a_restart() {
    use crate::accounts::antigravity::store::{usage_from_json, usage_to_json};
    use crate::providers::usage::{GroupedGroup, GroupedUsage, UsageWindow};
    let mut usage = std::collections::HashMap::new();
    usage.insert(
        "1".to_owned(),
        GroupedUsage {
            groups: vec![GroupedGroup {
                name: "Gemini 4 Argon".into(),
                bars: vec![(
                    "Week".into(),
                    UsageWindow {
                        projected: false,
                        percent: 100.0,
                        resets_at: Some(1_794_700_000.0),
                    },
                )],
            }],
            fetched: 1_794_380_000.0,
            source: Some("cli".to_string()),
        },
    );
    assert_eq!(usage_from_json(&usage_to_json(&usage)), usage);
    assert!(usage_from_json("not json").is_empty());
}

mod delegate_quota {
    use super::*;
    use crate::delegate::options::Tool;
    use crate::delegate::quota;

    const AGY_QUOTA: &str = include_str!("testdata/agy-quota.json");
    const STATUS: &str = r#"{"userStatus":{"email":"a@example.com"}}"#;
    const LISTEN: &str = "COMMAND PID USER FD TYPE DEVICE SIZE/OFF NODE NAME\nagy 777 me 12u IPv4 0x1 0t0 TCP 127.0.0.1:55483 (LISTEN)\n";

    fn serving(tag: &str) -> Rig {
        Rig::with_procs(
            tag,
            FakeProcs::new()
                .answer("/usr/bin/pgrep -x agy", "777\n")
                .answer("/usr/sbin/lsof -nP -a -p 777 -iTCP -sTCP:LISTEN", LISTEN),
            FakeApps::new(),
        )
    }

    fn read(rig: &Rig) -> Option<quota::Quota> {
        quota::load(&rig.root.join("state"), Tool::Agy)
    }

    #[test]
    fn a_sync_with_a_running_agy_leaves_every_pool_for_the_delegate_command() {
        let rig = serving("dq-pools");
        rig.set_live(&fake_login("1234", "a@example.com", "t1"));
        rig.http.ok(200, STATUS);
        rig.http.ok(200, AGY_QUOTA);
        rig.store.sync(false);
        let q = read(&rig).unwrap();
        assert!(q.signed_in);
        assert_eq!(q.fetched, 100.0);
        let names: Vec<&str> = q.pools.iter().map(|p| p.name.as_str()).collect();
        assert_eq!(
            names,
            ["Gemini Models", "Claude and GPT models", "Gemini 4 Argon"]
        );
    }

    #[test]
    fn switching_account_removes_the_old_accounts_pools() {
        let rig = serving("dq-switch");
        rig.set_live(&fake_login("1", "a@example.com", "ta"));
        rig.save("2", &fake_login("2", "b@example.com", "tb"));
        rig.http.ok(200, STATUS);
        rig.http.ok(200, AGY_QUOTA);
        rig.store.sync(false);
        assert!(read(&rig).is_some());
        rig.store.switch_to("2").unwrap();
        assert!(read(&rig).is_none());
    }

    #[test]
    fn no_login_is_signed_out_and_no_server_leaves_nothing_new() {
        let rig = Rig::new("dq-out", FakeApps::new());
        rig.store.sync(false);
        assert!(!read(&rig).unwrap().signed_in);
        let rig = Rig::new("dq-quiet", FakeApps::new());
        rig.set_live(&fake_login("1234", "a@example.com", "t1"));
        rig.store.sync(false);
        assert!(read(&rig).is_none());
    }
}

#[test]
fn removing_an_account_forgets_its_shadow() {
    use crate::organizations::{Kind as OrgKind, Organizations, State};
    let rig = Rig::new("remove-shadow", FakeApps::new());
    rig.set_live(&fake_login("1", "a@example.com", "ta"));
    rig.store.sync(false);
    let orgs = Organizations::new(&rig.root);
    orgs.create("Acme", None, None).unwrap();
    orgs.set_organization(OrgKind::Antigravity, "1", "acme")
        .unwrap();
    rig.store.remove("1").unwrap();
    let State::Loaded(doc) = orgs.state() else {
        panic!("loaded");
    };
    assert!(!doc.shadow.accounts.contains_key("antigravity:1"));
}

mod stale_limits {
    use super::*;

    const LISTEN: &str = "COMMAND PID USER FD TYPE DEVICE SIZE/OFF NODE NAME\nagy 777 me 12u IPv4 0x1 0t0 TCP 127.0.0.1:55483 (LISTEN)\n";
    const HALF: &str = r#"{"response":{"groups":[{"displayName":"G","buckets":[{"window":"weekly","remainingFraction":0.5,"resetTime":"2099-01-01T00:00:00Z"}]}]}}"#;

    fn status(email: &str) -> String {
        format!(r#"{{"userStatus":{{"email":"{email}"}}}}"#)
    }

    fn serving(tag: &str) -> Rig {
        Rig::with_procs(
            tag,
            FakeProcs::new()
                .answer("/usr/bin/pgrep -x agy", "777\n")
                .answer("/usr/sbin/lsof -nP -a -p 777 -iTCP -sTCP:LISTEN", LISTEN),
            FakeApps::new(),
        )
    }

    fn answer(rig: &Rig, email: &str, quota: &str) {
        rig.http.ok(200, &status(email));
        rig.http.ok(200, quota);
    }

    #[test]
    fn an_unreachable_server_keeps_the_accounts_own_cached_limits() {
        let rig = serving("stale-fail");
        rig.set_live(&fake_login("1", "a@example.com", "ta"));
        answer(&rig, "a@example.com", HALF);
        rig.store.sync(false);
        assert!(rig.store.usage_report("1").is_some());
        rig.store.sync(false);
        assert!(rig.store.usage_report("1").is_some());
    }

    #[test]
    fn a_server_signed_in_as_someone_else_drops_the_cached_limits() {
        let rig = serving("stale-other");
        rig.set_live(&fake_login("2", "b@example.com", "tb"));
        answer(&rig, "b@example.com", HALF);
        rig.store.sync(false);
        assert!(rig.store.usage_report("2").is_some());
        answer(&rig, "a@example.com", HALF);
        rig.store.sync(false);
        assert!(rig.store.usage_report("2").is_none());
        let kept = crate::store::doc(&rig.root, super::super::store::USAGE_DOC)
            .unwrap()
            .unwrap_or_default();
        assert!(!kept.contains("\"2\""));
    }

    #[test]
    fn a_switch_keeps_the_new_accounts_own_numbers_when_nothing_answers() {
        let rig = serving("stale-switch-down");
        rig.set_live(&fake_login("2", "b@example.com", "tb"));
        rig.save("1", &fake_login("1", "a@example.com", "ta"));
        answer(&rig, "b@example.com", HALF);
        rig.store.sync(false);
        rig.store.switch_to("1").unwrap();
        rig.store.switch_to("2").unwrap();
        assert!(rig.store.usage_report("2").is_some());
    }

    #[test]
    fn a_switch_drops_the_new_accounts_old_numbers_when_another_account_answers() {
        let rig = serving("stale-switch-other");
        rig.set_live(&fake_login("2", "b@example.com", "tb"));
        rig.save("1", &fake_login("1", "a@example.com", "ta"));
        answer(&rig, "b@example.com", HALF);
        rig.store.sync(false);
        assert!(rig.store.usage_report("2").is_some());
        rig.store.switch_to("1").unwrap();
        answer(&rig, "a@example.com", HALF);
        answer(&rig, "a@example.com", HALF);
        rig.store.switch_to("2").unwrap();
        assert!(rig.store.usage_report("2").is_none());
    }

    #[test]
    fn an_answer_from_another_saved_account_after_switches_updates_that_accounts_numbers() {
        const FULL: &str = r#"{"response":{"groups":[{"displayName":"G","buckets":[{"window":"weekly","remainingFraction":0,"resetTime":"2099-01-01T00:00:00Z"}]}]}}"#;
        let rig = serving("other-saved");
        rig.set_live(&fake_login("2", "b@example.com", "tb"));
        rig.store.sync(false);
        rig.set_live(&fake_login("1", "a@example.com", "ta"));
        answer(&rig, "a@example.com", HALF);
        rig.store.sync(false);
        rig.at(500.0);
        answer(&rig, "a@example.com", HALF);
        answer(&rig, "a@example.com", FULL);
        rig.store.switch_to("2").unwrap();
        assert_eq!(rig.store.state().active_id.as_deref(), Some("2"));
        let first = rig.store.usage_report("1").unwrap();
        assert_eq!(first.bars()[0].percent, 100.0);
        assert_eq!(first.fetched, 500.0);
        assert!(rig.store.usage_report("2").is_none());
        let quota = crate::delegate::quota::load(
            &rig.root.join("state"),
            crate::delegate::options::Tool::Agy,
        );
        assert!(quota.is_none_or(|q| q.pools.is_empty()));
    }

    #[test]
    fn a_status_without_an_email_is_not_stored_under_the_active_account() {
        let rig = serving("stale-noemail");
        rig.set_live(&fake_login("1", "a@example.com", "ta"));
        rig.http.ok(200, r#"{"userStatus":{}}"#);
        rig.http.ok(200, HALF);
        rig.store.sync(false);
        assert!(rig.store.usage_report("1").is_none());
    }

    fn back_to_second(tag: &str) -> Rig {
        let rig = serving(tag);
        rig.set_live(&fake_login("2", "b@example.com", "tb"));
        rig.save("1", &fake_login("1", "a@example.com", "ta"));
        answer(&rig, "b@example.com", HALF);
        rig.store.sync(false);
        rig.at(1000.0);
        rig.store.switch_to("1").unwrap();
        rig.store.switch_to("2").unwrap();
        rig
    }

    fn fetched(rig: &Rig, id: &str) -> Option<f64> {
        rig.store.usage_report(id).map(|r| r.fetched)
    }

    fn quota_fetched(rig: &Rig) -> Option<f64> {
        crate::delegate::quota::load(&rig.root.join("state"), crate::delegate::options::Tool::Agy)
            .map(|q| q.fetched)
    }

    #[test]
    fn a_switch_is_followed_up_until_the_new_antigravity_answers_on_the_third_try() {
        let rig = back_to_second("follow-third");
        assert_eq!(fetched(&rig, "2"), Some(100.0));
        let calls = rig.http.calls();
        rig.at(1002.0);
        rig.store.follow_up();
        assert_eq!(rig.http.calls(), calls);
        rig.at(1006.0);
        rig.store.follow_up();
        assert!(rig.http.calls() > calls);
        assert_eq!(fetched(&rig, "2"), Some(100.0));
        rig.at(1012.0);
        answer(&rig, "b@example.com", HALF);
        rig.store.follow_up();
        assert_eq!(fetched(&rig, "2"), Some(1012.0));
        assert_eq!(quota_fetched(&rig), Some(1012.0));
        let done = rig.http.calls();
        rig.at(1020.0);
        rig.store.follow_up();
        assert_eq!(rig.http.calls(), done);
    }

    #[test]
    fn the_follow_up_gives_up_after_its_deadline() {
        let rig = back_to_second("follow-deadline");
        rig.at(1091.0);
        answer(&rig, "b@example.com", HALF);
        let calls = rig.http.calls();
        rig.store.follow_up();
        rig.at(1100.0);
        rig.store.follow_up();
        assert_eq!(rig.http.calls(), calls);
        assert_eq!(fetched(&rig, "2"), Some(100.0));
    }

    #[test]
    fn the_follow_up_stops_at_an_answer_from_another_account() {
        let rig = back_to_second("follow-foreign");
        rig.at(1006.0);
        answer(&rig, "a@example.com", HALF);
        rig.store.follow_up();
        assert!(rig.store.usage_report("2").is_none());
        let calls = rig.http.calls();
        rig.at(1012.0);
        rig.store.follow_up();
        assert_eq!(rig.http.calls(), calls);
    }

    #[test]
    fn numbers_not_yet_refreshed_keep_their_old_fetch_time() {
        let rig = back_to_second("follow-stale");
        assert_eq!(fetched(&rig, "2"), Some(100.0));
        assert_eq!(quota_fetched(&rig), Some(100.0));
    }

    #[test]
    fn an_automatic_switch_refreshes_the_limits_and_rewrites_the_quota_file() {
        let rig = serving("follow-auto");
        rig.set_live(&fake_login("1", "a@example.com", "ta"));
        rig.save("2", &fake_login("2", "b@example.com", "tb"));
        answer(&rig, "a@example.com", HALF);
        rig.store.sync(false);
        assert_eq!(quota_fetched(&rig), Some(100.0));
        rig.at(500.0);
        answer(&rig, "a@example.com", HALF);
        answer(&rig, "b@example.com", HALF);
        rig.store.switch_in_background("2").unwrap();
        assert_eq!(fetched(&rig, "2"), Some(500.0));
        assert_eq!(quota_fetched(&rig), Some(500.0));
    }

    #[test]
    fn a_follow_up_overtaken_by_a_switch_fetches_and_clears_nothing() {
        let rig = back_to_second("follow-overtaken");
        rig.at(1006.0);
        let (id, seq) = rig.store.follow_up_due(1006.0).unwrap();
        assert_eq!(id, "2");
        rig.store.switch_to("1").unwrap();
        answer(&rig, "b@example.com", HALF);
        let calls = rig.http.calls();
        let quota = quota_fetched(&rig);
        rig.store.follow_up_run(&id, seq);
        assert_eq!(rig.http.calls(), calls);
        assert_eq!(fetched(&rig, "2"), Some(100.0));
        assert_eq!(quota_fetched(&rig), quota);
        rig.at(1012.0);
        rig.store.follow_up();
        assert!(rig.http.calls() > calls);
    }

    #[test]
    fn an_automatic_switch_is_followed_up_too() {
        let rig = serving("follow-auto-late");
        rig.set_live(&fake_login("1", "a@example.com", "ta"));
        rig.save("2", &fake_login("2", "b@example.com", "tb"));
        rig.store.sync(false);
        rig.at(500.0);
        rig.store.switch_in_background("2").unwrap();
        assert_eq!(fetched(&rig, "2"), None);
        rig.at(506.0);
        answer(&rig, "b@example.com", HALF);
        rig.store.follow_up();
        assert_eq!(fetched(&rig, "2"), Some(506.0));
    }
}

#[test]
fn a_removal_of_the_account_in_use_that_kept_one_part_blocks_no_switch() {
    for stuck in [0, 2, 4] {
        let rig = Rig::new(&format!("stuck-part-{stuck}"), FakeApps::new());
        rig.set_live(&fake_login("2222", "b@example.com", "t2"));
        rig.store.sync(false);
        let filler: String = "FAKE-claim-".chars().cycle().take(4_200).collect();
        let long = fake_login("1111", "a@example.com", &filler);
        assert_eq!(rig.keychain.delete(LIVE_SERVICE, LIVE_ACCOUNT), Ok(()));
        std::fs::write(rig.token_file(), &long).unwrap();
        rig.store.sync(false);
        let part = crate::accounts::chunked::part_name("1111", stuck);
        assert!(rig.keychain.get(SERVICE, &part).is_some(), "{stuck}");

        rig.keychain.fail_delete_of(Some(&part));
        assert!(rig.store.remove("1111").is_err());
        rig.keychain.fail_delete_of(None);

        assert_eq!(rig.store.switch_to("2222"), Ok(()), "{stuck}");
    }
}
