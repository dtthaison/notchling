use super::*;
use crate::acting_ops_tests::FakeRoom;
use crate::consent_testkit::{agent_caller, app_caller, call_op, consent};
use crate::disk::folders::{write, Job, Recorded};
use crate::inbox_ops::InboxOps;
use notchling_events::MemorySink;
use std::collections::HashSet;
use std::time::{Duration, Instant};

struct Alive;

impl Procs for Alive {
    fn alive(&self, _job: &Job) -> bool {
        false
    }
}

struct Branches(HashSet<&'static str>);

impl Merged for Branches {
    fn merged(&self, _worktree: &std::path::Path, branch: &str) -> bool {
        self.0.contains(branch)
    }
}

struct Rig {
    data: tempfile::TempDir,
    root: tempfile::TempDir,
    trees: tempfile::TempDir,
    cleaner: Arc<Cleaner>,
    consent: Arc<ConsentOps>,
}

impl Drop for Rig {
    fn drop(&mut self) {
        self.consent.close();
    }
}

fn rig(merged: &[&'static str]) -> Rig {
    let data = tempfile::tempdir().unwrap();
    let root = tempfile::tempdir().unwrap();
    let trees = tempfile::tempdir().unwrap();
    let room = Arc::new(FakeRoom::default());
    let inbox = InboxOps::new(data.path().join("inbox"), room.clone());
    let consent = consent(room, inbox, Arc::new(MemorySink::new()));
    let cleaner = Cleaner::new(
        data.path().to_path_buf(),
        root.path().to_path_buf(),
        Arc::new(Branches(merged.iter().copied().collect())),
        Arc::new(Alive),
    );
    cleaner.set_consent(&consent);
    Rig {
        data,
        root,
        trees,
        cleaner,
        consent,
    }
}

impl Rig {
    fn add(&self, name: &str, branch: &str, at: i64, tree: bool) -> PathBuf {
        let target = self.root.path().join(name);
        std::fs::create_dir_all(target.join("debug")).unwrap();
        std::fs::write(target.join("debug/big"), vec![1u8; 8192]).unwrap();
        let worktree = self.trees.path().join(name);
        if tree {
            std::fs::create_dir_all(&worktree).unwrap();
        }
        assert!(write(
            self.data.path(),
            &Recorded {
                target: target.to_string_lossy().into_owned(),
                worktree: worktree.to_string_lossy().into_owned(),
                branch: Some(branch.to_string()),
                recorded_ms: at,
                jobs: Vec::new(),
            }
        ));
        target
    }

    fn cards(&self) -> String {
        call_op(&self.consent, &app_caller(), ops::CONSENT_LIST, json!({})).to_string()
    }

    fn state(&self, id: &str) -> String {
        self.consent
            .get_row(id)
            .map(|r| r.state.as_str().to_string())
            .unwrap_or_default()
    }

    fn eventually(&self, id: &str, want: &str) {
        let deadline = Instant::now() + Duration::from_secs(30);
        while self.state(id) != want && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(10));
        }
        assert_eq!(self.state(id), want);
    }
}

#[test]
fn nothing_to_clean_needs_no_card() {
    let r = rig(&[]);
    r.add("open", "agent/open", 1, true);
    let reply = r.cleaner.clean(&agent_caller(), &json!({})).unwrap();
    assert_eq!(reply["free"], true);
    assert_eq!(reply["cleaned"], 0);
    assert_eq!(reply["folders"].as_array().unwrap().len(), 1);
    assert_eq!(reply["folders"][0]["canDelete"], false);
}

#[test]
fn a_dry_run_lists_and_says_it_would_ask_without_opening_a_card() {
    let r = rig(&["agent/done"]);
    let done = r.add("done", "agent/done", 1, true);
    let reply = r
        .cleaner
        .clean(&agent_caller(), &json!({"dryRun": true}))
        .unwrap();
    assert_eq!(reply["dryRun"], true);
    assert_eq!(reply["would"], "ask");
    assert!(done.exists());
    assert!(!r.cards().contains("disk_clean"));
}

#[test]
fn a_clean_opens_a_card_and_allowing_it_deletes_only_the_marked_folders() {
    let r = rig(&["agent/done"]);
    let done = r.add("done", "agent/done", 1, true);
    let gone = r.add("gone", "agent/gone", 2, false);
    let open = r.add("open", "agent/open", 3, true);
    let reply = r.cleaner.clean(&agent_caller(), &json!({})).unwrap();
    let id = reply["request"]["id"].as_str().unwrap().to_string();
    assert_eq!(reply["state"], "waiting", "{reply}");
    assert!(done.exists() && gone.exists() && open.exists());
    let row = r.consent.get_row(&id).unwrap();
    assert_eq!(row.kind, DISK_CLEAN);
    assert_eq!(row.change["folders"].as_array().unwrap().len(), 2);
    let answered = call_op(
        &r.consent,
        &app_caller(),
        ops::CONSENT_ANSWER,
        json!({"consentId": id, "decision": "allow"}),
    );
    assert_eq!(answered["answered"], true, "{answered}");
    r.eventually(&id, "applied");
    assert!(!done.exists());
    assert!(!gone.exists());
    assert!(open.exists());
    let stored = r.consent.get_row(&id).unwrap();
    assert_eq!(stored.result.as_ref().unwrap()["cleaned"], 2);
    assert!(!done_line(&json!({"result": stored.result})).is_empty());
}

#[test]
fn denying_the_card_deletes_nothing() {
    let r = rig(&["agent/done"]);
    let done = r.add("done", "agent/done", 1, true);
    let reply = r.cleaner.clean(&agent_caller(), &json!({})).unwrap();
    let id = reply["request"]["id"].as_str().unwrap().to_string();
    call_op(
        &r.consent,
        &app_caller(),
        ops::CONSENT_ANSWER,
        json!({"consentId": id, "decision": "deny"}),
    );
    r.eventually(&id, "denied");
    assert!(done.exists());
}

#[test]
fn apply_keeps_a_folder_that_is_no_longer_deletable() {
    let r = rig(&["agent/done"]);
    let done = r.add("done", "agent/done", 1, true);
    let swapped = Cleaner::new(
        r.data.path().to_path_buf(),
        r.root.path().to_path_buf(),
        Arc::new(Branches(HashSet::new())),
        Arc::new(Alive),
    );
    let out = swapped.apply(&[done.to_string_lossy().into_owned()]);
    assert_eq!(out["cleaned"], 0);
    assert!(done.exists());
}

#[test]
fn the_clean_button_opens_the_same_card() {
    let r = rig(&["agent/done"]);
    r.add("done", "agent/done", 1, true);
    let item = Item::default();
    assert!(CleanButton::new(r.cleaner.clone()).answered(&item, ActionId::Discard));
    assert!(r.cards().contains("disk_clean"));
    assert!(!CleanButton::new(r.cleaner.clone()).answered(&item, ActionId::Continue));
    let bare = Cleaner::new(
        r.data.path().to_path_buf(),
        r.root.path().to_path_buf(),
        Arc::new(Branches(["agent/done"].into_iter().collect())),
        Arc::new(Alive),
    );
    let button = CleanButton::new(bare);
    assert!(!button.answered(&item, ActionId::Discard));
    assert_eq!(
        button.refusal_note().as_deref(),
        Some(notchling_locale::inbox::refused_clean())
    );
}

#[test]
fn the_clean_button_says_there_is_nothing_left_to_clean() {
    let r = rig(&[]);
    r.add("open", "agent/open", 1, true);
    let button = CleanButton::new(r.cleaner.clone());
    assert!(!button.answered(&Item::default(), ActionId::Discard));
    assert_eq!(
        button.refusal_note().as_deref(),
        Some(notchling_locale::disk::clean_nothing_now())
    );
    assert!(!r.cards().contains("disk_clean"));
}

#[test]
fn the_overview_lists_the_biggest_first_and_says_whether_anything_can_go() {
    let r = rig(&["agent/done"]);
    r.add("a", "agent/open", 1, true);
    let big = r.root.path().join("b");
    std::fs::create_dir_all(&big).unwrap();
    std::fs::write(big.join("blob"), vec![1u8; 200_000]).unwrap();
    assert!(write(
        r.data.path(),
        &Recorded {
            target: big.to_string_lossy().into_owned(),
            worktree: r.trees.path().join("b").to_string_lossy().into_owned(),
            branch: Some("agent/done".to_string()),
            recorded_ms: 5,
            jobs: Vec::new(),
        }
    ));
    let (top, can) = r.cleaner.overview(1);
    assert_eq!(top.len(), 1);
    assert_eq!(
        std::path::Path::new(&top[0].record.target).file_name(),
        Some(std::ffi::OsStr::new("b"))
    );
    assert!(can);
}

#[test]
fn the_text_lines_name_each_folder_and_the_total() {
    let r = rig(&["agent/done"]);
    r.add("done", "agent/done", 1, true);
    r.add("open", "agent/open", 2, true);
    let reply = r
        .cleaner
        .clean(&agent_caller(), &json!({"dryRun": true}))
        .unwrap();
    let lines = lines_of(&reply);
    assert_eq!(lines.len(), 3, "{lines:?}");
    assert!(lines[0].contains("done"));
    assert!(lines[1].contains("open"));
    assert_eq!(lines_of(&json!({"folders": []})).len(), 1);
}
