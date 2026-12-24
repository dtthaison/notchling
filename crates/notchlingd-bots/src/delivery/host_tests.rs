use super::{denied, ConfiguredHost, Keys};
use crate::delivery_facts::LiveStores;
use crate::delivery_train::rig_tests::{config_text, FakeSource};
use notchling_local_api::{ApiError, ErrorCode};
use notchling_work::delivery::train::gates::{Changes, GatePull, Gates, Reserved};
use notchling_work::delivery::train::host::{Host, HostError};
use notchling_work::github::write::{WriteResponse, WriteTransport};
use notchling_work::github::{Error, FakeGitHub, Repo};
use serde_json::{json, Value};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use zeroize::Zeroizing;

#[derive(Default)]
struct Asked {
    keys: Mutex<Vec<(String, String)>>,
    sent: Mutex<u32>,
}

impl Keys for Asked {
    fn key(&self, repo: &Repo, entry: &str) -> Result<Zeroizing<String>, HostError> {
        self.keys
            .lock()
            .expect("lock")
            .push((repo.full(), entry.to_string()));
        Err(HostError::Refused("not released in the test".into()))
    }
}

impl WriteTransport for Asked {
    fn send(
        &self,
        _: &'static str,
        _: &str,
        _: Option<&Value>,
        _: &str,
    ) -> Result<WriteResponse, Error> {
        *self.sent.lock().expect("lock") += 1;
        Err(Error::Unavailable("no network in the test"))
    }
}

fn repo() -> Repo {
    Repo::parse("o/n").expect("repo")
}

fn named_config() -> String {
    let mut value: Value = serde_json::from_str(&config_text(3)).expect("json");
    value["deliveryAppId"] = json!("123456");
    value["deliveryAppKey"] = json!("github-notchling-delivery-app-key");
    value.to_string()
}

fn host(text: Option<String>) -> (ConfiguredHost, Arc<Asked>, Arc<FakeSource>) {
    let asked = Arc::new(Asked::default());
    let source = Arc::new(FakeSource {
        config: Mutex::new(text),
    });
    let host = ConfiguredHost::new(source.clone(), asked.clone(), asked.clone());
    (host, asked, source)
}

#[test]
fn a_project_whose_config_names_no_app_stays_not_set_up_and_asks_for_nothing() {
    let (host, asked, _) = host(Some(config_text(3)));
    let err = host.main_tip(&repo(), "main").unwrap_err();
    assert!(matches!(&err, HostError::NotSetUp(t) if t.contains("deliveryAppId")));
    assert!(asked.keys.lock().expect("lock").is_empty());
    assert_eq!(*asked.sent.lock().expect("lock"), 0);
}

#[test]
fn a_missing_or_broken_config_stays_not_set_up() {
    let (host, asked, _) = host(None);
    assert!(matches!(
        host.main_tip(&repo(), "main"),
        Err(HostError::NotSetUp(_))
    ));
    let (host, _, _) = self::host(Some("{\"version\": 9}".into()));
    assert!(matches!(
        host.main_tip(&repo(), "main"),
        Err(HostError::NotSetUp(_))
    ));
    assert!(asked.keys.lock().expect("lock").is_empty());
}

#[test]
fn a_config_that_names_the_app_asks_the_vault_for_that_entry_only() {
    let (host, asked, _) = host(Some(named_config()));
    let err = host.main_tip(&repo(), "main").unwrap_err();
    assert!(matches!(err, HostError::Refused(_)));
    assert_eq!(
        *asked.keys.lock().expect("lock"),
        vec![(
            "o/n".to_string(),
            "github-notchling-delivery-app-key".to_string()
        )]
    );
    assert_eq!(*asked.sent.lock().expect("lock"), 0);
}

#[test]
fn check_runs_that_cannot_be_read_are_not_facts_about_the_pull() {
    let (host, _, _) = host(Some(named_config()));
    let stores = LiveStores::new(
        std::env::temp_dir().join("nl-host-facts-no-folder"),
        Arc::new(FakeGitHub::fake()),
        Arc::new(|| 0),
    );
    let pull = GatePull {
        number: 7,
        head: "1".repeat(40),
        draft: false,
        branch: "agent/x".into(),
        author: "maint".into(),
        created: None,
    };
    let changes = Changes {
        commits: 1,
        cut: false,
        files: Vec::new(),
    };
    let facts = host.with_stores(Arc::new(stores)).facts(
        &repo(),
        &pull,
        "main1",
        &changes,
        Reserved::default(),
    );
    assert!(matches!(facts, Err(HostError::Refused(_))), "{facts:?}");
}

#[test]
fn the_config_is_kept_within_the_wait() {
    let (host, _, source) = host(Some(config_text(3)));
    let host = host.looking_again_every(Duration::from_secs(3600));
    assert!(matches!(
        host.main_tip(&repo(), "main"),
        Err(HostError::NotSetUp(_))
    ));
    *source.config.lock().expect("lock") = Some(named_config());
    assert!(matches!(
        host.main_tip(&repo(), "main"),
        Err(HostError::NotSetUp(_))
    ));
}

#[test]
fn the_config_is_read_again_when_the_wait_is_over() {
    let (host, _, source) = host(Some(config_text(3)));
    let host = host.looking_again_every(Duration::ZERO);
    assert!(matches!(
        host.main_tip(&repo(), "main"),
        Err(HostError::NotSetUp(_))
    ));
    *source.config.lock().expect("lock") = Some(named_config());
    assert!(matches!(
        host.main_tip(&repo(), "main"),
        Err(HostError::Refused(_))
    ));
}

#[test]
fn a_key_entry_that_is_not_in_the_vault_is_not_set_up() {
    let missing = ApiError::new(ErrorCode::Failed, "No secret named x. Saved: none.");
    assert!(matches!(denied(&missing), HostError::NotSetUp(_)));
    let other = ApiError::new(ErrorCode::Failed, "the vault could not be read");
    assert!(matches!(denied(&other), HostError::Unavailable(_)));
}
