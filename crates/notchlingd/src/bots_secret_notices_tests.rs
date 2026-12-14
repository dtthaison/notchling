use super::*;
use crate::bots_broker::{Launch, Launcher, SecretSource};
use notchling_engine::bots::personal::connectors::Connector;
use std::collections::HashMap;
use std::path::PathBuf;

const PASSWORD: &str = "db-password-quiet-7731";

struct Listed(HashMap<String, String>);

impl SecretSource for Listed {
    fn value(&self, entry: &str) -> Option<String> {
        self.0.get(entry).cloned()
    }

    fn names(&self) -> Vec<String> {
        self.0.keys().cloned().collect()
    }
}

struct NoLaunch;

impl Launcher for NoLaunch {
    fn launch(&self, _connector: &Connector) -> Launch {
        Launch {
            program: PathBuf::from("/usr/bin/false"),
            args: Vec::new(),
            path: String::new(),
        }
    }
}

#[test]
fn a_vault_value_with_no_rule_for_the_bot_is_still_a_leak() {
    let dir = tempfile::tempdir().expect("temp");
    let source = Listed(HashMap::from([(
        "partner-db".to_string(),
        PASSWORD.to_string(),
    )]));
    let broker = Broker::new(
        dir.path().join("secrets.json"),
        Arc::new(source),
        Arc::new(NoLaunch),
        Arc::new(|| 1_000),
    );
    assert!(broker
        .masks_for("personal", "verifier")
        .mask(PASSWORD)
        .hits
        .is_empty());
    assert_eq!(
        broker.leaks_in(
            "personal",
            "verifier",
            &format!("It fails with {PASSWORD} set.")
        ),
        ["partner-db"]
    );
    assert!(broker
        .leaks_in("personal", "verifier", "It fails on start.")
        .is_empty());
}
