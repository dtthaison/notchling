use std::path::{Path, PathBuf};

use super::model::{ItemState, Scorecard, Stack};
use super::*;
use crate::test_golden::assert_golden;

fn fixtures() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/checks")
}

fn golden(name: &str) {
    let dir = fixtures().join(name);
    let found = scan(name, &DiskFiles::new(&dir.join("repo")), &NoSpawn);
    let now = serde_json::to_string_pretty(&found).unwrap_or_default() + "\n";
    let file = dir.join("scorecard.json");
    if std::env::var_os("UPDATE_GOLDEN").is_some() {
        std::fs::write(&file, &now).ok();
    }
    let kept = std::fs::read_to_string(&file).unwrap_or_default();
    assert_golden(&format!("checks/{name}"), &kept, &now);
}

#[test]
fn c_scorecard() {
    golden("c");
}

#[test]
fn rust_scorecard() {
    golden("rust");
}

#[test]
fn typescript_scorecard() {
    golden("typescript");
}

#[test]
fn python_scorecard() {
    golden("python");
}

#[test]
fn go_scorecard() {
    golden("go");
}

#[test]
fn dart_scorecard() {
    golden("dart");
}

#[test]
fn swift_scorecard() {
    golden("swift");
}

#[test]
fn monorepo_scorecard() {
    golden("monorepo");
}

fn state(card: &Scorecard, id: &str) -> Option<ItemState> {
    card.layers
        .iter()
        .flat_map(|l| l.items.iter())
        .find(|i| i.item == id)
        .map(|i| i.state)
}

#[test]
fn this_repository_read_in_place() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let found = scan_dir(&root);
    assert!(found.stacks.contains(&Stack::Rust));
    assert!(found.stacks.contains(&Stack::Dart));
    assert!(found
        .packages
        .iter()
        .any(|p| p.path == "crates/engine" && p.stack == Stack::Rust));
    assert!(!found.packages.iter().any(|p| p.path.contains("fixtures")));
    assert!(matches!(
        state(&found, "lockfile"),
        Some(ItemState::Present | ItemState::Partial)
    ));
    for id in ["agent-index", "build-entry", "ci-gate", "rules", "skills"] {
        assert_eq!(state(&found, id), Some(ItemState::Present), "{id}");
    }
    assert!(found.summary.good >= 3, "{:?}", found.summary);
    assert_eq!(found, scan_dir(&root));
}
