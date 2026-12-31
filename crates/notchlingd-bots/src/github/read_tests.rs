use super::*;
use notchling_work::bots::review_state::ProjectRepo;
use notchling_work::bots::{ItemEvent, State, WorkItem};
use notchling_work::github::write::WriteResponse;
use notchling_work::github::write_fake::{FakeWrite, FAKE_JWT, FAKE_TOKEN};
use std::sync::atomic::{AtomicU32, Ordering};

struct FakeKeys {
    asked: AtomicU32,
    refuse: Mutex<Option<&'static str>>,
}

impl Keys for FakeKeys {
    fn jwt(&self, _: &str, _: &str, _: &str, _: &str) -> Result<Zeroizing<String>, Failure> {
        self.asked.fetch_add(1, Ordering::SeqCst);
        if let Some(reason) = *self.refuse.lock().unwrap() {
            return Err(Failure::Refused(reason));
        }
        Ok(Zeroizing::new(FAKE_JWT.to_string()))
    }
}

struct Asked {
    write: Arc<FakeWrite>,
    permissions: Mutex<Vec<serde_json::Value>>,
    installed: Mutex<Option<serde_json::Value>>,
}

impl Asked {
    fn permissions(&self) -> Vec<serde_json::Value> {
        self.permissions.lock().unwrap().clone()
    }
}

impl WriteTransport for Asked {
    fn send(
        &self,
        method: &'static str,
        path: &str,
        body: Option<&serde_json::Value>,
        bearer: &str,
    ) -> Result<WriteResponse, Error> {
        if let Some(body) = body.filter(|_| path.ends_with("/access_tokens")) {
            let asked = body["permissions"].clone();
            self.permissions.lock().unwrap().push(asked);
        }
        let mut answer = self.write.send(method, path, body, bearer)?;
        let installed = self.installed.lock().unwrap().clone();
        if let Some(permissions) = installed.filter(|_| path.ends_with("/installation")) {
            let found = json!({"id": 42, "permissions": permissions});
            answer.body = found.to_string().into_bytes();
        }
        Ok(answer)
    }
}

struct Rig {
    tokens: AppReadTokens,
    asked: Arc<Asked>,
    write: Arc<FakeWrite>,
    keys: Arc<FakeKeys>,
    store: Arc<BotStore>,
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
        refuse: Mutex::new(None),
    });
    let app_ids: AppIds = Arc::new(|project| {
        (project == "p").then(|| AppRef {
            id: "1".into(),
            key: "k".into(),
        })
    });
    let asked = Arc::new(Asked {
        write: write.clone(),
        permissions: Mutex::default(),
        installed: Mutex::default(),
    });
    Rig {
        tokens: AppReadTokens::new(store.clone(), app_ids, keys.clone(), asked.clone()),
        store,
        asked,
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
    for (reason, said) in [
        ("key_not_released", KEY_HELD),
        ("key_denied", KEY_DENIED),
        ("key_invalid", KEY_INVALID),
        ("no_app_id", NO_APP),
        ("vault_off", VAULT_OFF),
    ] {
        *rig.keys.refuse.lock().unwrap() = Some(reason);
        let got = rig.tokens.token(&repo("owner/name")).unwrap();
        assert_eq!(got, Err(Error::Unavailable(said)), "{reason}");
    }
    assert_eq!(rig.write.mints(), 0);
}

#[test]
fn reads_ask_only_for_read_permissions() {
    let perms = read_permissions(&READS_OF_CI);
    assert_eq!(perms.as_object().unwrap().len(), 7);
    for (_, level) in perms.as_object().unwrap() {
        assert_eq!(level, "read");
    }
}

#[test]
fn a_read_asks_for_the_checks_only_as_far_as_the_installation_grants_them() {
    let mut rig = rig();
    let granted: Arc<Mutex<Vec<&'static str>>> = Arc::default();
    let saved = granted.clone();
    rig.tokens = rig.tokens.with_grants(Arc::new(move |project| {
        assert_eq!(project, "p");
        saved.lock().unwrap().clone()
    }));
    let mint = |now: &[&'static str]| {
        *granted.lock().unwrap() = now.to_vec();
        rig.tokens.token(&repo("owner/name")).unwrap().unwrap();
        rig.asked.permissions.lock().unwrap().last().cloned()
    };
    let plain = mint(&[]).unwrap();
    for name in READS_OF_CI {
        assert!(plain.get(name).is_none(), "{name}");
    }
    let asked = mint(&["checks", "statuses"]).unwrap();
    assert_eq!(asked["checks"], "read");
    assert_eq!(asked["statuses"], "read");
    assert!(asked.get("actions").is_none());
    assert_eq!(asked["contents"], "read");
    mint(&["checks", "statuses"]);
    assert_eq!(rig.write.mints(), 2);
}

fn granted_both() -> Rig {
    let mut rig = rig();
    rig.tokens = rig
        .tokens
        .with_grants(Arc::new(|_| vec!["checks", "statuses"]));
    rig
}

#[test]
fn a_permission_taken_back_leaves_the_other_reads_and_is_known_as_missing() {
    let left = json!({"contents": "write", "metadata": "read", "statuses": "read"});
    for (installed, still) in [(Some(left), &["statuses"][..]), (None, &[][..])] {
        let rig = granted_both();
        *rig.asked.installed.lock().unwrap() = installed;
        rig.write.fail_next("POST", "/access_tokens", 422);
        let read = || rig.tokens.token(&repo("owner/name")).unwrap();
        assert_eq!(read().unwrap().as_str(), FAKE_TOKEN);
        let asked = rig.asked.permissions();
        let both = read_permissions(&["checks", "statuses"]);
        assert_eq!(asked, [both.clone(), read_permissions(&[])], "{still:?}");

        for _ in 0..2 {
            assert_eq!(read().unwrap().as_str(), FAKE_TOKEN);
        }
        let asked = rig.asked.permissions();
        assert_eq!(asked.last(), Some(&read_permissions(still)));
        assert_eq!(asked.iter().filter(|p| **p == both).count(), 1);
        assert_eq!(asked.len(), 2 + still.len());
    }
}

#[test]
fn a_permission_given_back_is_asked_for_again() {
    let rig = granted_both();
    rig.write.fail_next("POST", "/access_tokens", 422);
    let read = || rig.tokens.token(&repo("owner/name")).unwrap().unwrap();
    read();
    for (_, until, _) in rig.tokens.missing.lock().unwrap().values_mut() {
        *until = Instant::now();
    }
    read();
    let both = read_permissions(&["checks", "statuses"]);
    assert_eq!(rig.asked.permissions().last(), Some(&both));
}

#[test]
fn a_refused_permission_is_forgotten_when_an_item_is_queued_again() {
    let rig = granted_both();
    let mut item = WorkItem::new("w", "p", "bug", "t", 1);
    item.state = State::Building;
    rig.store.insert_item(&item).unwrap();
    rig.write.fail_next("POST", "/access_tokens", 422);
    let read = || rig.tokens.token(&repo("owner/name")).unwrap().unwrap();
    read();
    read();
    let both = read_permissions(&["checks", "statuses"]);
    assert_eq!(rig.asked.permissions().last(), Some(&read_permissions(&[])));
    for event in [ItemEvent::Stop, ItemEvent::QueuedLabel] {
        rig.store.apply("w", event, 2, None).unwrap();
    }
    read();
    assert_eq!(rig.asked.permissions().last(), Some(&both));
}

#[test]
fn only_a_refused_permission_is_asked_for_once_more_and_only_once() {
    for (status, asks) in [(422, 2), (500, 1), (403, 1)] {
        let rig = granted_both();
        for _ in 0..2 {
            rig.write.fail_next("POST", "/access_tokens", status);
        }
        let token = rig.tokens.token(&repo("owner/name")).unwrap();
        assert!(token.is_err(), "{status}");
        assert_eq!(rig.asked.permissions().len(), asks, "{status}");
    }
    let rig = rig();
    rig.write.fail_next("POST", "/access_tokens", 422);
    assert!(rig.tokens.token(&repo("owner/name")).unwrap().is_err());
    assert_eq!(rig.asked.permissions().len(), 1);
}

#[test]
fn app_clients_do_not_cross_an_organization_or_key_change() {
    let r = rig();
    let repo = repo("owner/name");
    let mut app = AppRef {
        id: "1".into(),
        key: "k".into(),
    };
    let first = r.tokens.client(&repo, "a", &app, &[]);
    assert!(!Arc::ptr_eq(
        &first,
        &r.tokens.client(&repo, "b", &app, &[])
    ));
    app.key.push('x');
    assert!(!Arc::ptr_eq(
        &first,
        &r.tokens.client(&repo, "a", &app, &[])
    ));
}
