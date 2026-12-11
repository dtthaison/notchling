use crate::acting_ops_tests::FakeRoom;
use crate::consent_ops::ConsentOps;
use crate::consent_testkit::{agent_caller, app_caller, call_op, consent, item_for};
use crate::file_asks::{outside, said, FileAsks};
use crate::inbox_ops::InboxOps;
use crate::limits_ops_tests::TempDir;
use crate::op_group::OpGroup;
use notchling_engine::consent::FILE_EDIT;
use notchling_events::MemorySink;
use notchling_local_api::{ops, ApiError, OpSpec};
use serde_json::{json, Value};
use std::path::PathBuf;
use std::sync::Arc;

const VALUE: &str = "fixture-value-never-shown";

struct Rig {
    consent: Arc<ConsentOps>,
    inbox: Arc<InboxOps>,
    asks: Arc<FileAsks>,
    folder: PathBuf,
    _tmp: TempDir,
}

impl Drop for Rig {
    fn drop(&mut self) {
        self.consent.close();
    }
}

fn rig(tag: &str) -> Rig {
    let tmp = TempDir::new(&format!("file-asks-{tag}"));
    let folder = tmp.path("project");
    std::fs::create_dir_all(&folder).ok();
    let folder = std::fs::canonicalize(&folder).unwrap_or(folder);
    std::fs::write(folder.join(".env"), format!("API_KEY={VALUE}\n")).ok();
    std::fs::write(folder.join("blob.bin"), [0u8, 1, 2, 3]).ok();
    let room = Arc::new(FakeRoom::default());
    let inbox = InboxOps::new(tmp.path("inbox"), room.clone());
    let consent = consent(room, inbox.clone(), Arc::new(MemorySink::new()));
    let asks = FileAsks::new(consent.clone());
    Rig {
        consent,
        inbox,
        asks,
        folder,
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

impl Rig {
    fn path(&self, name: &str) -> String {
        self.folder.join(name).display().to_string()
    }

    fn ask(&self, args: Value) -> Result<Value, ApiError> {
        self.asks
            .call(&agent_caller(), ops::FILE_EDIT_REQUEST, &args)
    }

    fn card(&self) -> String {
        let reply = self
            .ask(json!({"path": self.path(".env"), "reason": "set the API key"}))
            .expect("ask");
        assert_eq!(reply["state"], "waiting", "{reply}");
        reply["request"]["id"].as_str().unwrap().to_string()
    }

    fn done(&self, id: &str, saved: bool) -> Result<Value, ApiError> {
        self.asks.call(
            &app_caller(),
            ops::FILE_EDIT_DONE,
            &json!({"consentId": id, "saved": saved}),
        )
    }
}

#[test]
fn the_request_is_an_agent_act_and_done_is_the_apps() {
    let r = rig("tiers");
    assert_eq!(
        r.asks.spec(ops::FILE_EDIT_REQUEST),
        Some(OpSpec::AGENT_ACTS)
    );
    assert_eq!(r.asks.spec(ops::FILE_EDIT_DONE), Some(OpSpec::APP));
    let id = r.card();
    let err = r
        .asks
        .call(
            &agent_caller(),
            ops::FILE_EDIT_DONE,
            &json!({"consentId": id, "saved": true}),
        )
        .unwrap_err();
    assert_eq!(reason(&err), "app_only");
}

#[test]
fn the_card_opens_the_editor_and_never_carries_the_text() {
    let r = rig("card");
    let id = r.card();
    let row = r.consent.get_row(&id).unwrap();
    assert_eq!(row.kind, FILE_EDIT);
    assert_eq!(row.target, r.path(".env"));
    assert_eq!(row.change["secret"], true);
    let item = item_for(&r.inbox, &id);
    assert_eq!(item["open"]["file_edit"], json!(r.path(".env")));
    assert_eq!(item["open"]["consent"], json!(id));
    assert!(item["title"]
        .as_str()
        .unwrap()
        .ends_with("asks you to edit .env"));
    let seen = format!(
        "{}{}",
        json!([row.change, row.request, row.facts, row.target, row.reason]),
        serde_json::to_string(&item).unwrap()
    );
    assert!(!seen.contains(VALUE));
}

#[test]
fn a_save_reaches_the_agent_as_saved_only() {
    let r = rig("saved");
    let id = r.card();
    let reply = r.done(&id, true).expect("done");
    assert_eq!(reply["saved"], true);
    let got = call_op(
        &r.consent,
        &agent_caller(),
        ops::CONSENT_GET,
        json!({"id": id}),
    );
    assert_eq!(got["state"], "applied", "{got}");
    assert_eq!(got["result"]["saved"], true);
    assert!(said(&got).starts_with("Saved"));
    assert!(!got.to_string().contains(VALUE));
    assert!(r.done(&id, true).is_err());
}

#[test]
fn a_cancel_reaches_the_agent_as_cancelled() {
    let r = rig("cancel");
    let id = r.card();
    r.done(&id, false).expect("done");
    let got = call_op(
        &r.consent,
        &agent_caller(),
        ops::CONSENT_GET,
        json!({"id": id}),
    );
    assert_eq!(got["result"]["saved"], false);
    assert!(said(&got).starts_with("Cancelled"));
}

#[test]
fn files_the_editor_cannot_take_are_refused() {
    let r = rig("refuse");
    let refusal = |path: String| r.ask(json!({"path": path, "reason": "why"})).unwrap_err();
    let big = r.folder.join("big.txt");
    std::fs::write(&big, vec![b'a'; 1024 * 1024 + 1]).ok();
    let refused: Vec<ApiError> = [
        r.path("blob.bin"),
        r.path("none.txt"),
        r.folder.display().to_string(),
        big.display().to_string(),
    ]
    .into_iter()
    .map(refusal)
    .collect();
    for error in &refused {
        assert_eq!(reason(error), "not_editable");
        assert_eq!(error.message, refused[0].message);
    }
    assert_eq!(reason(&refusal("relative.txt".to_string())), "usage");
    let none = r.ask(json!({"path": r.path(".env")})).unwrap_err();
    assert_eq!(reason(&none), "no_reason");
}

#[test]
fn a_secret_name_linked_to_a_plain_target_stays_secret() {
    let r = rig("secret-link");
    std::fs::create_dir_all(r.folder.join("config")).ok();
    let real = r.folder.join("config/prod.txt");
    std::fs::write(&real, format!("TOKEN={VALUE}\n")).ok();
    let link = r.folder.join(".env.prod");
    std::os::unix::fs::symlink(&real, &link).ok();
    let reply = r
        .ask(json!({"path": link.display().to_string(), "reason": "set the token"}))
        .expect("ask");
    let id = reply["request"]["id"].as_str().unwrap().to_string();
    let row = r.consent.get_row(&id).unwrap();
    assert_eq!(row.target, real.display().to_string());
    assert_eq!(row.change["secret"], true);
    let item = item_for(&r.inbox, &id);
    assert_eq!(item["open"]["file_edit_secret"], true);
    let plain = r
        .ask(json!({"path": real.display().to_string(), "reason": "plain", "key": "plain"}))
        .expect("ask");
    let plain_id = plain["request"]["id"].as_str().unwrap().to_string();
    assert_eq!(
        r.consent.get_row(&plain_id).unwrap().change["secret"],
        false
    );
}

#[test]
fn the_card_names_the_resolved_path_and_whether_it_is_outside() {
    let r = rig("resolved");
    std::fs::create_dir_all(r.folder.join("sub")).ok();
    let link = r.folder.join("sub/linked.env");
    std::os::unix::fs::symlink(r.folder.join(".env"), &link).ok();
    for asked in [r.path("sub/../.env"), link.display().to_string()] {
        let reply = r
            .ask(json!({"path": asked, "reason": "set the key", "key": asked}))
            .expect("ask");
        let id = reply["request"]["id"].as_str().unwrap().to_string();
        let row = r.consent.get_row(&id).unwrap();
        assert_eq!(row.target, r.path(".env"));
        assert_eq!(row.change["path"], json!(r.path(".env")));
        assert_eq!(row.change["outside"], true);
        let item = item_for(&r.inbox, &id);
        assert_eq!(item["open"]["file_edit"], json!(r.path(".env")));
        assert!(item["detail"]
            .as_str()
            .unwrap()
            .starts_with(&format!("{} is outside", r.path(".env"))));
        r.done(&id, false).ok();
    }
    let env = r.folder.join(".env");
    assert!(!outside(&env, Some(&r.folder.display().to_string())));
    assert!(outside(&env, Some("/elsewhere")));
    assert!(outside(&env, None));
}
