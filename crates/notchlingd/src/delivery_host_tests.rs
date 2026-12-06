use super::{ConfiguredHost, Keys};
use crate::delivery_train::rig_tests::{config_text, FakeSource};
use notchling_engine::delivery::train::host::{Host, HostError};
use notchling_engine::github::write::{WriteResponse, WriteTransport};
use notchling_engine::github::{Error, Repo};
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
fn the_config_is_read_again_only_after_the_wait() {
    let (host, _, source) = host(Some(config_text(3)));
    let host = host.looking_again_every(Duration::from_millis(40));
    assert!(matches!(
        host.main_tip(&repo(), "main"),
        Err(HostError::NotSetUp(_))
    ));
    *source.config.lock().expect("lock") = Some(named_config());
    assert!(matches!(
        host.main_tip(&repo(), "main"),
        Err(HostError::NotSetUp(_))
    ));
    std::thread::sleep(Duration::from_millis(60));
    assert!(matches!(
        host.main_tip(&repo(), "main"),
        Err(HostError::Refused(_))
    ));
}
