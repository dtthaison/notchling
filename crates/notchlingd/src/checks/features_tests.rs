use crate::acting_ops_tests::FakeRoom;
use crate::checks_asks::ChecksAsks;
use crate::checks_ops::ChecksOps;
use crate::cited::Cited;
use crate::consent_ops::ConsentOps;
use crate::consent_testkit::{agent_caller, app_caller, consent};
use crate::inbox_ops::InboxOps;
use crate::limits_ops_tests::TempDir;
use crate::op_group::OpGroup;
use notchling_engine::checks::{card, features};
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

#[test]
fn an_empty_draft_or_list_is_refused() {
    let r = rig("empty");
    std::fs::write(r.project.join("README.md"), "# Shop\n").ok();
    let drafted = r.propose(json!({})).expect_err("empty draft");
    assert_eq!(reason(&drafted), "empty");
    let sent = r
        .propose(json!({"content": {"version": 1, "features": []}}))
        .expect_err("empty list");
    assert_eq!(reason(&sent), "empty");
    assert!(!r.file().exists());
    assert!(r.consent.store().open_rows().unwrap_or_default().is_empty());
}

#[test]
fn a_target_must_be_a_test_host_and_the_card_names_it() {
    let r = rig("host");
    let mut prod = content(&["a"]);
    prod["targets"] = json!([{"id": "web", "kind": "test", "url": "https://shop.example.com"}]);
    prod["features"][0]["journeys"][0]["steps"] = json!(["Open the shop", "Pay"]);
    let err = r
        .propose(json!({"content": prod.clone()}))
        .expect_err("not a test host");
    assert_eq!(reason(&err), "invalid");
    assert!(err.message.contains("not a test host"), "{}", err.message);
    let mut staging = prod;
    staging["targets"][0]["url"] = json!("https://staging.example.com");
    let id = r.card(json!({"content": staging}));
    let row = r.consent.get_row(&id).expect("row");
    assert_eq!(row.facts[1]["line"], "consent-checks-features-steps");
    assert_eq!(row.facts[1]["args"]["count"], 2);
    assert_eq!(row.facts[2]["line"], "consent-checks-features-targets");
    assert_eq!(row.facts[2]["args"]["count"], 1);
    assert_eq!(
        row.facts[2]["args"]["targets"],
        "web https://staging.example.com"
    );
}

fn fact_named<'a>(row_facts: &'a Value, line: &str) -> &'a Value {
    row_facts
        .as_array()
        .and_then(|all| all.iter().find(|f| f["line"] == line))
        .unwrap_or(&Value::Null)
}

#[test]
fn the_card_shows_each_journey_title_and_its_step_count() {
    let r = rig("journeys");
    let mut map = content(&["shop", "cart"]);
    map["features"][0]["journeys"] = json!([
        {"id": "buy", "title": "Buy a gift card", "steps": ["Open", "Pick", "Pay"]},
        {"id": "browse", "title": "Browse the shop"}
    ]);
    let id = r.card(json!({"content": map}));
    let row = r.consent.get_row(&id).expect("row");
    let journeys = fact_named(&row.facts, "consent-checks-features-journeys");
    assert_eq!(journeys["args"]["count"], 3);
    assert_eq!(
        journeys["args"]["journeys"],
        json!([
            {"feature": "shop", "title": "Buy a gift card", "count": 3},
            {"feature": "shop", "title": "Browse the shop", "count": 0},
            {"feature": "cart", "title": "cart", "count": 0}
        ])
    );
    assert!(!journeys.to_string().contains("Pick"));
}

#[test]
fn a_map_the_card_cannot_show_in_full_opens_no_card() {
    let r = rig("too-big");
    let features: Vec<Value> = (0..10)
        .map(|f| {
            let journeys: Vec<Value> = (0..15)
                .map(
                    |j| json!({"id": format!("j{j}"), "title": format!("{j} {}", "w".repeat(150))}),
                )
                .collect();
            json!({"id": format!("f{f}"), "title": "F", "journeys": journeys})
        })
        .collect();
    let err = r
        .propose(json!({"content": {"version": 1, "features": features}}))
        .expect_err("too big for a card");
    assert_eq!(reason(&err), "too_long");
    assert!(err.message.contains("can't show"), "{}", err.message);
    assert!(r.consent.store().open_rows().unwrap_or_default().is_empty());
    assert!(!r.file().exists());
}

#[cfg(not(unix))]
#[test]
fn a_system_that_cannot_write_safely_is_refused_before_any_card() {
    let r = rig("unsupported");
    let err = r
        .propose(json!({"content": content(&["a"])}))
        .expect_err("unsupported");
    assert_eq!(reason(&err), "unsupported");
    assert!(r.consent.store().open_rows().unwrap_or_default().is_empty());
}

#[test]
fn one_lock_serves_every_spelling_of_a_project_path() {
    let r = rig("lock-key");
    let sub = r.project.join("sub");
    std::fs::create_dir_all(&sub).ok();
    let plain = super::project_lock(&r.project);
    let dotted = super::project_lock(&sub.join(".."));
    assert!(Arc::ptr_eq(&plain, &dotted));
    linked_lock_is_shared(&r, &plain);
}

#[cfg(unix)]
fn linked_lock_is_shared(r: &Rig, plain: &Arc<std::sync::Mutex<()>>) {
    let alias = r._tmp.path("alias");
    std::os::unix::fs::symlink(&r.project, &alias).expect("alias");
    assert!(Arc::ptr_eq(plain, &super::project_lock(&alias)));
}

#[cfg(not(unix))]
fn linked_lock_is_shared(_: &Rig, _: &Arc<std::sync::Mutex<()>>) {}

#[test]
fn every_target_is_on_the_card_in_full() {
    let r = rig("targets");
    let mut many = content(&["a"]);
    let targets: Vec<Value> = (0..features::MAX_TARGETS)
        .map(|i| {
            json!({
                "id": format!("target-{i}-{}", "t".repeat(50)),
                "kind": "test",
                "url": format!("https://staging.example.com/{i}/{}", "p".repeat(160)),
            })
        })
        .collect();
    many["targets"] = json!(targets);
    let id = r.card(json!({"content": many}));
    let row = r.consent.get_row(&id).expect("row");
    assert_eq!(row.facts[2]["line"], "consent-checks-features-targets");
    assert_eq!(row.facts[2]["args"]["count"], features::MAX_TARGETS);
    let shown = row.facts[2]["args"]["targets"]
        .as_str()
        .unwrap_or_default()
        .to_string();
    assert!(!shown.contains('…'), "{shown}");
    assert!(shown.chars().count() <= card::TARGETS);
    for i in 0..features::MAX_TARGETS {
        assert!(
            shown.contains(&format!("https://staging.example.com/{i}/")),
            "{i}"
        );
    }
}

#[test]
fn a_file_named_like_the_folder_is_refused_at_request() {
    let r = rig("folder-file");
    let blocker = r.project.join(".notchling");
    std::fs::write(&blocker, "mine").ok();
    let err = r
        .propose(json!({"content": content(&["a"])}))
        .expect_err("not a folder");
    assert_eq!(reason(&err), "unreadable");
    assert!(err.message.contains("not a folder"), "{}", err.message);
    assert_eq!(
        std::fs::read_to_string(&blocker).ok().as_deref(),
        Some("mine")
    );
    assert!(r.consent.store().open_rows().unwrap_or_default().is_empty());
    let read = r.read();
    assert_eq!(read["found"], true);
    assert_eq!(read["valid"], false);
}

#[test]
fn an_existing_map_that_cannot_be_read_is_refused_and_kept() {
    let r = rig("unreadable");
    std::fs::create_dir_all(r.project.join(".notchling")).ok();
    let big = 1024 * 1024 + 1;
    std::fs::write(r.file(), vec![b' '; big]).ok();
    let over = r
        .propose(json!({"content": content(&["a"])}))
        .expect_err("oversized");
    assert_eq!(reason(&over), "unreadable");
    assert_eq!(
        std::fs::metadata(r.file()).map(|m| m.len()).ok(),
        Some(big as u64)
    );
    std::fs::remove_file(r.file()).ok();
    std::fs::create_dir_all(r.file()).ok();
    let folder = r
        .propose(json!({"content": content(&["a"])}))
        .expect_err("folder");
    assert_eq!(reason(&folder), "unreadable");
    assert!(r.file().is_dir());
    std::fs::remove_dir(r.file()).ok();
    unreadable_file_is_refused(&r);
}

#[cfg(unix)]
fn unreadable_file_is_refused(r: &Rig) {
    use std::os::unix::fs::PermissionsExt;
    let mine = content(&["mine"]).to_string();
    std::fs::write(r.file(), &mine).ok();
    std::fs::set_permissions(r.file(), std::fs::Permissions::from_mode(0o000)).ok();
    let still_readable = std::fs::read(r.file()).is_ok();
    let result = r.propose(json!({"content": content(&["a"])}));
    std::fs::set_permissions(r.file(), std::fs::Permissions::from_mode(0o644)).ok();
    if !still_readable {
        let err = result.expect_err("unreadable");
        assert_eq!(reason(&err), "unreadable");
    }
    assert_eq!(std::fs::read_to_string(r.file()).ok(), Some(mine));
}

#[cfg(not(unix))]
fn unreadable_file_is_refused(_: &Rig) {}

#[cfg(unix)]
fn outside(r: &Rig) -> PathBuf {
    let dir = r._tmp.path("outside");
    std::fs::create_dir_all(&dir).ok();
    std::fs::write(dir.join("features.json"), "keep").ok();
    std::fs::canonicalize(&dir).unwrap_or(dir)
}

#[cfg(unix)]
fn untouched(dir: &std::path::Path) {
    assert_eq!(
        std::fs::read_to_string(dir.join("features.json"))
            .ok()
            .as_deref(),
        Some("keep")
    );
    let names = std::fs::read_dir(dir)
        .map(Iterator::count)
        .unwrap_or_default();
    assert_eq!(names, 1);
}

#[cfg(unix)]
fn plant(r: &Rig, dir: &std::path::Path, link_folder: bool) {
    use std::os::unix::fs::symlink;
    let folder = r.project.join(".notchling");
    if link_folder {
        symlink(dir, &folder).expect("link folder");
    } else {
        std::fs::create_dir_all(&folder).ok();
        symlink(dir.join("features.json"), r.file()).expect("link file");
    }
}

#[cfg(unix)]
#[test]
fn a_linked_folder_or_map_is_refused_at_request() {
    for (tag, link_folder) in [("req-file", false), ("req-folder", true)] {
        let r = rig(tag);
        let dir = outside(&r);
        plant(&r, &dir, link_folder);
        let err = r
            .propose(json!({"content": content(&["a"])}))
            .expect_err("link");
        assert_eq!(reason(&err), "link", "{tag}");
        untouched(&dir);
        assert!(r.consent.store().open_rows().unwrap_or_default().is_empty());
    }
}

#[cfg(unix)]
#[test]
fn a_link_planted_after_the_card_is_refused_at_apply() {
    for (tag, link_folder) in [("apply-file", false), ("apply-folder", true)] {
        let r = rig(tag);
        let dir = outside(&r);
        let id = r.card(json!({"content": content(&["a"])}));
        plant(&r, &dir, link_folder);
        let err = r.allow(&id).expect_err("link");
        assert!(
            matches!(reason(&err).as_str(), "link" | "stale"),
            "{tag}: {}",
            reason(&err)
        );
        untouched(&dir);
    }
}

#[cfg(unix)]
#[test]
fn a_planted_temp_file_link_is_never_written_through() {
    use notchling_engine::checks::write_under::temp_name;
    let r = rig("temp");
    let dir = outside(&r);
    let folder = r.project.join(".notchling");
    std::fs::create_dir_all(&folder).ok();
    for name in [
        format!(".features.json.{}.tmp", std::process::id()),
        ".features.json.tmp".to_string(),
    ] {
        std::os::unix::fs::symlink(dir.join("features.json"), folder.join(name)).expect("plant");
    }
    let id = r.card(json!({"content": content(&["a"])}));
    r.allow(&id).expect("allow");
    untouched(&dir);
    let written = std::fs::symlink_metadata(r.file()).expect("written");
    assert!(written.is_file());
    assert_eq!(r.read()["valid"], true);
    let one = temp_name("features.json");
    let two = temp_name("features.json");
    assert_ne!(one, two);
    assert!(one.starts_with(".features.json.") && one.ends_with(".tmp"));
}

#[test]
fn two_applies_at_once_write_once_and_the_other_is_stale() {
    use notchling_engine::checks::features::parse_value;
    let r = rig("race");
    let a = parse_value(&content(&["a"])).expect("a").to_bytes();
    let b = parse_value(&content(&["b"])).expect("b").to_bytes();
    for round in 0..20 {
        std::fs::remove_file(r.file()).ok();
        let gate = std::sync::Barrier::new(2);
        let (one, two) = std::thread::scope(|s| {
            let first = s.spawn(|| {
                gate.wait();
                super::replace(&r.project, &a, &Value::Null).map_err(|e| reason(&e))
            });
            let second = s.spawn(|| {
                gate.wait();
                super::replace(&r.project, &b, &Value::Null).map_err(|e| reason(&e))
            });
            (first.join().expect("first"), second.join().expect("second"))
        });
        assert_eq!(
            usize::from(one.is_ok()) + usize::from(two.is_ok()),
            1,
            "round {round}"
        );
        let (winner, lost) = if one.is_ok() { ("a", two) } else { ("b", one) };
        assert_eq!(lost, Err("stale".to_string()), "round {round}");
        let read = r.read();
        assert_eq!(read["valid"], true);
        assert_eq!(read["content"]["features"][0]["id"], winner);
    }
}
