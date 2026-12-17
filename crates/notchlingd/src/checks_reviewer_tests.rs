use super::*;
use crate::op_group::OpGroup;
use notchling_engine::bots::model::{Follow, Instance, TemplateRef};
use notchling_engine::bots::review_state::ProjectRepo;
use notchling_engine::organizations::PERSONAL_ID;
use notchling_local_api::{ops, Caller, ClientKind, Tier};
use serde_json::{json, Value};
use std::path::PathBuf;

fn instance(bot: &str, project: &str, level: Level) -> Instance {
    Instance {
        bot: bot.to_string(),
        project: project.to_string(),
        organization: PERSONAL_ID.to_string(),
        level,
        follow: Follow::Pin,
        template: TemplateRef {
            id: "review".to_string(),
            version: 1,
            hash: "h".to_string(),
        },
    }
}

fn store_with(rows: &[Instance]) -> BotStore {
    let store = BotStore::in_memory_for_tests();
    for row in rows {
        store
            .upsert_instance(row)
            .unwrap_or_else(|e| panic!("{e:?}"));
    }
    store
}

const FOLDER: &str = "/work/demo";

#[test]
fn a_reviewer_on_at_any_level_above_off_is_found_for_its_folder() {
    for level in [Level::Active, Level::ReviewOnly, Level::Watch] {
        let store = store_with(&[instance(crate::bots_review::BOT, FOLDER, level)]);
        assert_eq!(reviewer_level(&store, Path::new(FOLDER)), Some(level));
    }
}

#[test]
fn a_reviewer_that_is_off_another_bot_or_another_folder_is_not_found() {
    let store = store_with(&[
        instance(crate::bots_review::BOT, FOLDER, Level::Off),
        instance("builder", FOLDER, Level::Active),
        instance(crate::bots_review::BOT, "/work/other", Level::Active),
    ]);
    assert_eq!(reviewer_level(&store, Path::new(FOLDER)), None);
}

#[test]
fn a_named_project_is_found_through_its_repository_root() {
    let store = store_with(&[instance(crate::bots_review::BOT, "demo", Level::ReviewOnly)]);
    store
        .set_project_repo(&ProjectRepo {
            project: "demo".to_string(),
            repo: "owner/demo".to_string(),
            root: format!("{FOLDER}/"),
            trusted: Vec::new(),
        })
        .unwrap_or_else(|e| panic!("{e:?}"));
    assert_eq!(
        reviewer_level(&store, Path::new(FOLDER)),
        Some(Level::ReviewOnly)
    );
    assert_eq!(reviewer_level(&store, Path::new("/work/else")), None);
}

fn agent() -> Caller {
    Caller {
        tier: Tier::Agent,
        client: ClientKind::Cli,
        peer: None,
        pid: None,
    }
}

fn rust_fixture() -> String {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../engine/tests/fixtures/checks/rust/repo")
        .canonicalize()
        .map(|p| p.display().to_string())
        .unwrap_or_default()
}

fn review_item(reply: &Value) -> Value {
    reply["scorecard"]["layers"]
        .as_array()
        .into_iter()
        .flatten()
        .flat_map(|l| l["items"].as_array().cloned().unwrap_or_default())
        .find(|i| i["item"] == json!("review"))
        .unwrap_or_default()
}

fn scan_review(checks: &ChecksOps) -> Value {
    let reply = checks
        .call(&agent(), ops::CHECKS_SCAN, &json!({"path": rust_fixture()}))
        .unwrap_or_default();
    review_item(&reply)
}

#[test]
fn checks_scan_counts_the_linked_reviewer_bot() {
    let plain = ChecksOps::new(Arc::new(|| 0));
    let without = scan_review(&plain);
    assert_eq!(without["state"], json!("missing"));
    let linked = ChecksOps::new(Arc::new(|| 0));
    let asked = rust_fixture();
    linked.link_reviewer(Arc::new(move |folder: &Path| {
        (folder.display().to_string() == asked).then_some(Level::ReviewOnly)
    }));
    let with = scan_review(&linked);
    assert_eq!(with["state"], json!("present"));
    assert_eq!(with["evidence"][0]["file"], json!("Notchling Reviewer"));
    let off = ChecksOps::new(Arc::new(|| 0));
    off.link_reviewer(Arc::new(|_: &Path| Some(Level::Off)));
    assert_eq!(scan_review(&off)["state"], json!("missing"));
}
