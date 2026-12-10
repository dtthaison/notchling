use super::*;
use crate::switches::SwitchFlag;
use notchling_engine::bots::BotStore;
use std::sync::Arc;

struct Root(std::path::PathBuf);

impl Drop for Root {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn installed(name: &str) -> (Root, Arc<PersonalOps>) {
    let dir = std::env::temp_dir().join(format!("nl-bridge-bots-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("dir");
    let ops = PersonalOps::new(
        dir.clone(),
        Arc::new(BotStore::open(&dir).expect("store")),
        SwitchFlag::in_memory("bots", "Bots are off.", true),
        Arc::new(|| 1_000),
        Arc::new(|_job| {}),
    );
    ops.call(
        &crate::bridge_backend::bridge_caller(),
        ops::BOTS_PERSONAL_INSTALL,
        &json!({}),
    )
    .expect("install");
    (Root(dir), ops)
}

#[test]
fn a_mac_without_personal_bots_answers_invalid() {
    let e = call(None, "bots.memory", &json!({"bot": "assistant"})).expect_err("none");
    assert_eq!(e, BridgeFailure::invalid(NO_BOTS));
}

#[test]
fn the_phone_reads_memory_and_the_journal_and_stops_all() {
    let (_root, ops) = installed("reads");
    let mem = call(Some(&ops), "bots.memory", &json!({"bot": "assistant"})).expect("memory");
    assert_eq!(mem["bot"], "assistant");
    assert!(mem["entries"].is_array());
    assert_eq!(mem["episodes"], json!([]));
    let day = call(
        Some(&ops),
        "bots.journal",
        &json!({"bot": "assistant", "day": "1970-01-01"}),
    )
    .expect("journal");
    assert_eq!(day["day"], "1970-01-01");
    assert!(day["steps"].is_array());
    let stopped = call(Some(&ops), "bots.stopAll", &json!({})).expect("stop");
    assert_eq!(stopped, json!({"stopped": 0}));
    let unknown = call(Some(&ops), "bots.memory", &json!({"bot": "nobody"})).expect_err("unknown");
    assert!(matches!(unknown, BridgeFailure { .. }));
}
