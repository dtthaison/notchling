use super::*;
use crate::github_app_wiring::AppRef;
use notchling_work::bots::review_state::ProjectRepo;
use notchling_work::github::write_fake::{FakeWrite, FAKE_JWT, FAKE_TOKEN};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};

struct FakeKeys {
    asked: AtomicU32,
    refuse: AtomicBool,
    off: AtomicBool,
}

impl Keys for FakeKeys {
    fn jwt(&self, _: &str, _: &str, _: &str, _: &str) -> Result<Zeroizing<String>, Failure> {
        self.asked.fetch_add(1, Ordering::SeqCst);
        if self.off.load(Ordering::SeqCst) {
            return Err(Failure::Refused("vault_off"));
        }
        if self.refuse.load(Ordering::SeqCst) {
            return Err(Failure::Refused("key_denied"));
        }
        Ok(Zeroizing::new(FAKE_JWT.to_string()))
    }
}

struct Rig {
    tokens: AppReadTokens,
    write: Arc<FakeWrite>,
    keys: Arc<FakeKeys>,
}

fn rig() -> Rig {
    let store = Arc::new(BotStore::in_memory_for_tests());
    store
        .set_project_repo(&ProjectRepo {
            project: "p".into(),
            repo: "owner/name".into(),
            root: "/nl-fixture/p".into(),
            trusted: vec![],
        })
        .unwrap();
    let write = Arc::new(FakeWrite::new("owner/name"));
    let keys = Arc::new(FakeKeys {
        asked: AtomicU32::new(0),
        refuse: AtomicBool::new(false),
        off: AtomicBool::new(false),
    });
    let app_ids: AppIds = Arc::new(|project| {
        (project == "p").then(|| AppRef {
            id: "1".into(),
            key: "k".into(),
        })
    });
    let transport: Arc<dyn WriteTransport> = write.clone();
    Rig {
        tokens: AppReadTokens::new(store, app_ids, keys.clone(), transport),
        write,
        keys,
    }
}

fn repo(text: &str) -> Repo {
    Repo::parse(text).unwrap()
}

#[test]
fn a_watched_repository_with_an_app_reads_with_one_cached_installation_token() {
    let rig = rig();
    let first = rig.tokens.token(&repo("owner/name")).unwrap().unwrap();
    let again = rig.tokens.token(&repo("owner/name")).unwrap().unwrap();
    assert_eq!(first.as_str(), FAKE_TOKEN);
    assert_eq!(again.as_str(), FAKE_TOKEN);
    assert_eq!(rig.write.mints(), 1);
    assert_eq!(rig.keys.asked.load(Ordering::SeqCst), 1);
    assert!(rig.write.acts().is_empty());
}

#[test]
fn a_repository_no_project_watches_falls_back_without_asking_for_a_key() {
    let rig = rig();
    assert!(rig.tokens.token(&repo("other/repo")).is_none());
    assert_eq!(rig.keys.asked.load(Ordering::SeqCst), 0);
}

#[test]
fn a_key_the_vault_does_not_release_stops_the_read() {
    let rig = rig();
    rig.keys.refuse.store(true, Ordering::SeqCst);
    let got = rig.tokens.token(&repo("owner/name")).unwrap();
    assert_eq!(got, Err(Error::Unavailable("app key not released")));
    assert_eq!(rig.write.mints(), 0);

    rig.keys.off.store(true, Ordering::SeqCst);
    let got = rig.tokens.token(&repo("owner/name")).unwrap();
    assert_eq!(got, Err(Error::Unavailable("the vault is off")));
}

#[test]
fn reads_ask_only_for_read_permissions() {
    let perms = read_permissions();
    for (_, level) in perms.as_object().unwrap() {
        assert_eq!(level, "read");
    }
}

#[test]
fn app_clients_do_not_cross_an_organization_or_key_change() {
    let r = rig();
    let repo = repo("owner/name");
    let mut app = AppRef {
        id: "1".into(),
        key: "k".into(),
    };
    let first = r.tokens.client(&repo, "a", &app);
    assert!(!Arc::ptr_eq(&first, &r.tokens.client(&repo, "b", &app)));
    app.key.push('x');
    assert!(!Arc::ptr_eq(&first, &r.tokens.client(&repo, "a", &app)));
}
