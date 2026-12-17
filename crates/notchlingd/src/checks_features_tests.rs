use crate::acting_ops_tests::FakeRoom;
use crate::checks_asks::ChecksAsks;
use crate::checks_ops::ChecksOps;
use crate::cited::Cited;
use crate::consent_ops::ConsentOps;
use crate::consent_testkit::{agent_caller, app_caller, consent};
use crate::inbox_ops::InboxOps;
use crate::limits_ops_tests::TempDir;
use crate::op_group::OpGroup;
use notchling_engine::consent::CHECKS_APPROVE;
use notchling_events::MemorySink;
use notchling_local_api::{ops, ApiError, OpSpec};
use serde_json::{json, Value};
use std::path::PathBuf;
use std::sync::Arc;

const README: &str =
    "# Shop\n\n## Features\n\n- **Search**: find things.\n- Gift cards: send one.\n";

struct Rig {
    consent: Arc<ConsentOps>,
    asks: Arc<ChecksAsks>,
    project: PathBuf,
    _tmp: TempDir,
}

impl Drop for Rig {
    fn drop(&mut self) {
        self.consent.close();
    }
}

fn rig(tag: &str) -> Rig {
    let tmp = TempDir::new(&format!("checks-features-{tag}"));
    let project = tmp.path("project");
    std::fs::create_dir_all(&project).ok();
    std::fs::write(project.join("README.md"), README).ok();
    let project = std::fs::canonicalize(&project).unwrap_or(project);
    let data = tmp.path("data");
    std::fs::create_dir_all(&data).ok();
    let room = Arc::new(FakeRoom::default());
    let inbox = InboxOps::new(tmp.path("inbox"), room.clone());
    let consent = consent(room, inbox, Arc::new(MemorySink::new()));
    let checks = ChecksOps::with_data(Arc::new(|| 0), Some(&data), None);
    let asks = ChecksAsks::new(consent.clone(), checks);
    Rig {
        consent,
        asks,
        project,
        _tmp: tmp,
    }
}

fn reason(error: &ApiError) -> String {
    error
        .data
        .as_ref()
        .and_then(|data| data.get("reason"))
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string()
}

fn content(ids: &[&str]) -> Value {
    let features: Vec<Value> = ids
        .iter()
        .map(|id| json!({"id": id, "title": id, "surfaces": [], "entryPoints": [], "journeys": [{"id": "main", "title": id}]}))
        .collect();
    json!({"version": 1, "features": features})
}

impl Rig {
    fn path(&self) -> String {
        self.project.display().to_string()
    }

    fn file(&self) -> PathBuf {
        self.project.join(".notchling/features.json")
    }

    fn read(&self) -> Value {
        self.asks
            .call(
                &agent_caller(),
                ops::CHECKS_FEATURES,
                &json!({"path": self.path()}),
            )
            .expect("read")
    }

    fn propose(&self, extra: Value) -> Result<Value, ApiError> {
        let mut args = json!({"path": self.path(), "reason": "walk the app"});
        if let (Some(map), Some(more)) = (args.as_object_mut(), extra.as_object()) {
            map.extend(more.clone());
        }
        self.asks
            .call(&agent_caller(), ops::CHECKS_FEATURES_REQUEST_SET, &args)
    }

    fn card(&self, extra: Value) -> String {
        let reply = self.propose(extra).expect("propose");
        assert_eq!(reply["state"], "waiting", "{reply}");
        reply["request"]["id"]
            .as_str()
            .unwrap_or_default()
            .to_string()
    }

    fn allow(&self, id: &str) -> Result<Value, ApiError> {
        let row = self.consent.get_row(id).expect("row");
        let mut args = row.change["apply"]["args"].clone();
        args["consentId"] = json!(id);
        Cited::apply(
            &*self.asks,
            &app_caller(),
            ops::CHECKS_FEATURES_SET,
            &args,
            &|_| Ok(json!({})),
        )
    }
}

#[test]
fn reads_are_agent_reads_and_the_write_is_app_only_behind_a_card() {
    let r = rig("tiers");
    assert_eq!(r.asks.spec(ops::CHECKS_FEATURES), Some(OpSpec::AGENT_READ));
    assert_eq!(
        r.asks.spec(ops::CHECKS_FEATURES_DRAFT),
        Some(OpSpec::AGENT_READ)
    );
    assert_eq!(
        r.asks.spec(ops::CHECKS_FEATURES_REQUEST_SET),
        Some(OpSpec::AGENT_ACTS)
    );
    assert_eq!(r.asks.spec(ops::CHECKS_FEATURES_SET), Some(OpSpec::APP));
    let cited: &dyn Cited = &*r.asks;
    assert!(cited.claims(ops::CHECKS_FEATURES_SET, &json!({})));
}

#[test]
fn reading_shows_missing_valid_and_invalid_files() {
    let r = rig("read");
    let none = r.read();
    assert_eq!(none["found"], false);
    assert_eq!(none["valid"], false);
    assert_eq!(none["content"], Value::Null);
    std::fs::create_dir_all(r.project.join(".notchling")).ok();
    std::fs::write(r.file(), content(&["a", "b"]).to_string()).ok();
    let good = r.read();
    assert_eq!(good["valid"], true);
    assert_eq!(good["features"], 2);
    assert_eq!(good["journeys"], 2);
    assert_eq!(good["sha256"].as_str().map(str::len), Some(64));
    assert_eq!(good["content"]["features"][1]["id"], "b");
    std::fs::write(r.file(), "{\"version\": 3}").ok();
    let bad = r.read();
    assert_eq!(bad["found"], true);
    assert_eq!(bad["valid"], false);
    assert!(bad["error"].as_str().is_some_and(|e| e.contains("version")));
}

#[test]
fn the_draft_comes_from_the_project_and_writes_nothing() {
    let r = rig("draft");
    let reply = r
        .asks
        .call(
            &agent_caller(),
            ops::CHECKS_FEATURES_DRAFT,
            &json!({"path": r.path()}),
        )
        .expect("draft");
    assert_eq!(reply["features"], 2);
    assert_eq!(reply["draft"]["features"][0]["id"], "search");
    assert_eq!(reply["sources"], json!(["README.md"]));
    assert_eq!(reply["current"]["found"], false);
    assert!(!r.file().exists());
}

#[test]
fn proposing_opens_one_card_and_allowing_writes_the_file_shown() {
    let r = rig("card");
    let id = r.card(json!({"expectSha256": null}));
    let row = r.consent.get_row(&id).expect("row");
    assert_eq!(row.kind, CHECKS_APPROVE);
    assert_eq!(row.change["action"], "features_set");
    assert_eq!(row.change["features"], 2);
    assert_eq!(row.change["before"], Value::Null);
    assert_eq!(row.change["apply"]["op"], ops::CHECKS_FEATURES_SET);
    assert_eq!(row.facts[0]["line"], "consent-checks-features-new");
    assert_eq!(row.facts[0]["args"]["features"], "search, gift-cards");
    assert!(!r.file().exists());
    let done = r.allow(&id).expect("allow");
    assert_eq!(done["done"], true);
    assert_eq!(done["sha256"], row.change["sha256"]);
    let read = r.read();
    assert_eq!(read["valid"], true);
    assert_eq!(read["sha256"], row.change["sha256"]);
    assert!(r.allow(&id).is_err());
}

#[test]
fn a_file_changed_after_the_card_is_not_overwritten() {
    let r = rig("stale");
    let id = r.card(json!({"content": content(&["one"])}));
    std::fs::create_dir_all(r.project.join(".notchling")).ok();
    std::fs::write(r.file(), content(&["mine"]).to_string()).ok();
    let err = r.allow(&id).expect_err("stale");
    assert_eq!(reason(&err), "stale");
    assert_eq!(r.read()["content"]["features"][0]["id"], "mine");
}

#[test]
fn an_expected_hash_that_no_longer_matches_is_refused_at_once() {
    let r = rig("expect");
    std::fs::create_dir_all(r.project.join(".notchling")).ok();
    std::fs::write(r.file(), content(&["a"]).to_string()).ok();
    let err = r
        .propose(json!({"expectSha256": null, "content": content(&["b"])}))
        .expect_err("stale");
    assert_eq!(reason(&err), "stale");
    let sha = r.read()["sha256"].clone();
    let other = r
        .propose(json!({"expectSha256": "0".repeat(64), "content": content(&["b"])}))
        .expect_err("stale");
    assert_eq!(reason(&other), "stale");
    let id = r.card(json!({"expectSha256": sha, "content": content(&["b"])}));
    let row = r.consent.get_row(&id).expect("row");
    assert_eq!(row.facts[0]["line"], "consent-checks-features-replace");
    assert_eq!(row.change["before"], sha);
    r.allow(&id).expect("allow");
    assert_eq!(r.read()["content"]["features"][0]["id"], "b");
}

#[test]
fn a_dry_run_opens_no_card_and_writes_nothing() {
    let r = rig("dry");
    let reply = r.propose(json!({"dryRun": true})).expect("dry run");
    assert_eq!(reply["dryRun"], true);
    assert_eq!(reply["would"], "ask");
    assert_eq!(reply["change"]["action"], "features_set");
    assert!(r.consent.store().open_rows().unwrap_or_default().is_empty());
    assert!(!r.file().exists());
}

#[test]
fn a_key_returns_the_same_card_and_refuses_a_different_request() {
    let r = rig("key");
    let first = r.card(json!({"consent": {"key": "k1"}}));
    let again = r.card(json!({"consent": {"key": "k1"}}));
    assert_eq!(first, again);
    let err = r
        .propose(json!({"consent": {"key": "k1"}, "content": content(&["x"])}))
        .expect_err("reused");
    assert_eq!(reason(&err), "key_reused");
}

#[test]
fn invalid_content_and_no_change_are_refused() {
    let r = rig("refuse");
    let bad = r
        .propose(json!({"content": {"version": 1, "features": [{"id": "x"}]}}))
        .expect_err("invalid");
    assert_eq!(reason(&bad), "invalid");
    let id = r.card(json!({"content": content(&["a"])}));
    r.allow(&id).expect("allow");
    let same = r
        .propose(json!({"content": content(&["a"])}))
        .expect_err("same");
    assert_eq!(reason(&same), "no_change");
}

#[test]
fn a_card_cannot_write_other_content_than_it_shows() {
    let r = rig("other");
    let id = r.card(json!({"content": content(&["a"])}));
    let row = r.consent.get_row(&id).expect("row");
    let mut args = row.change["apply"]["args"].clone();
    args["content"] = content(&["evil"]);
    args["consentId"] = json!(id);
    let err = Cited::apply(
        &*r.asks,
        &app_caller(),
        ops::CHECKS_FEATURES_SET,
        &args,
        &|_| Ok(json!({})),
    )
    .expect_err("other content");
    assert_eq!(reason(&err), "needs_consent");
    assert!(!r.file().exists());
}
