use crate::acting_ops_tests::FakeRoom;
use crate::checks_asks::offers::ITEM_PREFIX;
use crate::checks_asks::ChecksAsks;
use crate::checks_ops::ChecksOps;
use crate::consent_ops::ConsentOps;
use crate::consent_testkit::{agent_caller, app_caller, consent};
use crate::inbox_ops::InboxOps;
use crate::limits_ops_tests::TempDir;
use crate::op_group::OpGroup;
use notchling_engine::consent::{CHECKS_APPROVE, CHECKS_SETUP};
use notchling_engine::inbox::State;
use notchling_events::MemorySink;
use notchling_local_api::ops;
use notchling_work::checks::approvals::Approval;
use notchling_work::checks::gate::ProjectGate;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::Arc;

const FILE: &str = r#"{"version":1,"sets":{"fast":{"budgetSeconds":20,"steps":[{"id":"ok","run":["/bin/echo","hi"]}]}},"env":{"pass":["PATH"]}}"#;
const CHANGED: &str = r#"{"version":1,"sets":{"fast":{"budgetSeconds":20,"steps":[{"id":"ok","run":["/bin/echo","bye"]}]}},"env":{"pass":["PATH"]}}"#;

struct Rig {
    consent: Arc<ConsentOps>,
    checks: Arc<ChecksOps>,
    asks: Arc<ChecksAsks>,
    inbox: Arc<InboxOps>,
    main: PathBuf,
    tmp: TempDir,
}

impl Drop for Rig {
    fn drop(&mut self) {
        self.consent.close();
    }
}

fn with_checks(folder: &Path, file: &str) {
    std::fs::create_dir_all(folder.join(".notchling")).expect("folder");
    std::fs::write(folder.join(".notchling/checks.json"), file).expect("checks");
}

fn rig(tag: &str) -> Rig {
    let tmp = TempDir::new(&format!("checks-inherit-{tag}"));
    let main = tmp.path("main");
    std::fs::create_dir_all(main.join(".git").join("worktrees")).expect("git");
    with_checks(&main, FILE);
    let main = std::fs::canonicalize(&main).expect("main");
    let data = tmp.path("data");
    std::fs::create_dir_all(&data).expect("data");
    let room = Arc::new(FakeRoom::default());
    let inbox = InboxOps::new(tmp.path("inbox"), room.clone());
    let consent = consent(room, inbox.clone(), Arc::new(MemorySink::new()));
    let checks = ChecksOps::with_data(Arc::new(crate::acting_ops::now_ms), Some(&data), None);
    checks.link_inbox(inbox.clone());
    let asks = ChecksAsks::new(consent.clone(), checks.clone());
    Rig {
        consent,
        checks,
        asks,
        inbox,
        main,
        tmp,
    }
}

impl Rig {
    fn worktree(&self, name: &str, file: &str) -> PathBuf {
        let gitdir = self.main.join(".git").join("worktrees").join(name);
        std::fs::create_dir_all(&gitdir).expect("gitdir");
        std::fs::write(gitdir.join("commondir"), "../..\n").expect("commondir");
        let tree = self.tmp.path(name);
        std::fs::create_dir_all(&tree).expect("tree");
        std::fs::write(tree.join(".git"), format!("gitdir: {}\n", gitdir.display()))
            .expect("dot git");
        std::fs::write(
            gitdir.join("gitdir"),
            format!("{}\n", tree.join(".git").display()),
        )
        .expect("back link");
        with_checks(&tree, file);
        std::fs::canonicalize(&tree).expect("tree")
    }

    fn config(&self, folder: &Path) -> Value {
        self.checks
            .call(
                &app_caller(),
                ops::CHECKS_CONFIG_GET,
                &json!({"path": folder.display().to_string()}),
            )
            .expect("config")
    }

    fn set_up(&self, folder: &Path) {
        let path = folder.display().to_string();
        let hash = self.config(folder)["sets"][0]["hash"].clone();
        self.checks
            .call(
                &app_caller(),
                ops::CHECKS_CONFIG_APPROVE,
                &json!({"path": path, "set": "fast", "hash": hash}),
            )
            .expect("approve");
        self.checks
            .call(
                &app_caller(),
                ops::CHECKS_GATE_SET,
                &json!({"path": path, "on": true}),
            )
            .expect("gate on");
    }

    fn tick(&self, folders: &[PathBuf]) -> Vec<String> {
        self.asks.offer_tick(folders)
    }

    fn open_offers(&self) -> Vec<String> {
        self.inbox
            .items()
            .into_iter()
            .filter(|i| i.id.starts_with(ITEM_PREFIX) && i.state == State::Open)
            .map(|i| i.id)
            .collect()
    }

    fn open_cards(&self, folder: &Path) -> usize {
        let project = folder.display().to_string();
        self.consent
            .store()
            .open_rows()
            .unwrap_or_default()
            .into_iter()
            .filter(|r| r.kind == CHECKS_APPROVE || r.kind == CHECKS_SETUP)
            .filter(|r| r.state.open())
            .filter(|r| r.change["project"] == json!(project))
            .count()
    }

    fn rows_of(&self, folder: &Path) -> Vec<Approval> {
        let project = folder.display().to_string();
        self.checks
            .sets
            .approvals_ref()
            .expect("approvals")
            .all()
            .into_iter()
            .filter(|a| a.project == project)
            .collect()
    }

    fn gate_off(&self, folder: &Path) {
        self.checks
            .call(
                &app_caller(),
                ops::CHECKS_GATE_SET,
                &json!({"path": folder.display().to_string(), "on": false}),
            )
            .expect("gate off");
    }

    fn gate_on(&self, folder: &Path) -> bool {
        self.checks
            .gate_settings_of(&folder.display().to_string())
            .is_ok_and(|g| g.on)
    }
}

#[test]
fn a_worktree_with_the_same_checks_gets_the_approval_and_gate_with_no_offer_or_card() {
    let r = rig("same");
    r.set_up(&r.main);
    let tree = r.worktree("w1", FILE);
    assert!(r.tick(std::slice::from_ref(&tree)).is_empty());
    assert!(r.open_offers().is_empty());
    assert_eq!(r.open_cards(&tree), 0);
    assert!(r.gate_on(&tree));
    let main_gate = r.checks.gate_settings_of(&r.main.display().to_string());
    let tree_gate = r
        .checks
        .gate_settings_of(&tree.display().to_string())
        .expect("tree gate");
    assert_eq!(tree_gate.from, Some(r.main.display().to_string()));
    let tree_gate = ProjectGate {
        from: None,
        ..tree_gate
    };
    assert_eq!(main_gate.ok(), Some(tree_gate));
    let config = r.config(&tree);
    assert_eq!(config["sets"][0]["state"], "approved", "{config}");
    assert_eq!(
        config["sets"][0]["approvedFrom"],
        json!(r.main.display().to_string())
    );
    let main_config = r.config(&r.main);
    assert!(main_config["sets"][0].get("approvedFrom").is_none());
    let asked = r.asks.call(
        &agent_caller(),
        ops::CHECKS_SETUP_REQUEST,
        &json!({"path": tree.display().to_string()}),
    );
    assert!(asked.is_err(), "{asked:?}");
    assert_eq!(r.open_cards(&tree), 0);
}

#[test]
fn a_worktree_whose_checks_changed_still_asks() {
    let r = rig("changed");
    r.set_up(&r.main);
    let tree = r.worktree("w1", CHANGED);
    assert_eq!(r.tick(std::slice::from_ref(&tree)).len(), 1);
    assert!(!r.gate_on(&tree));
    let config = r.config(&tree);
    assert_eq!(config["sets"][0]["state"], "not_approved", "{config}");
    let run = r.checks.call(
        &app_caller(),
        ops::CHECKS_RUN,
        &json!({"path": tree.display().to_string()}),
    );
    let reason = run.err().and_then(|e| e.data).map(|d| d["reason"].clone());
    assert_eq!(reason, Some(json!("not_approved")));
}

#[test]
fn a_worktree_changed_after_inheriting_asks_again() {
    let r = rig("changed-later");
    r.set_up(&r.main);
    let tree = r.worktree("w1", FILE);
    assert!(r.tick(std::slice::from_ref(&tree)).is_empty());
    with_checks(&tree, CHANGED);
    assert_eq!(r.config(&tree)["sets"][0]["state"], "changed");
    assert_eq!(r.tick(std::slice::from_ref(&tree)).len(), 1);
}

#[test]
fn another_repository_with_the_same_checks_still_asks() {
    let r = rig("other-repo");
    r.set_up(&r.main);
    let other = r.tmp.path("other");
    std::fs::create_dir_all(other.join(".git")).expect("git");
    with_checks(&other, FILE);
    let other = std::fs::canonicalize(&other).expect("other");
    assert_eq!(r.tick(std::slice::from_ref(&other)).len(), 1);
    assert!(!r.gate_on(&other));
    assert_eq!(r.config(&other)["sets"][0]["state"], "not_approved");
}

#[test]
fn a_worktree_turned_off_after_inheriting_stays_off() {
    let r = rig("off-stays");
    r.set_up(&r.main);
    let tree = r.worktree("w1", FILE);
    assert!(r.tick(std::slice::from_ref(&tree)).is_empty());
    r.checks
        .call(
            &app_caller(),
            ops::CHECKS_GATE_SET,
            &json!({"path": tree.display().to_string(), "on": false}),
        )
        .expect("gate off");
    r.tick(std::slice::from_ref(&tree));
    r.config(&tree);
    assert!(!r.gate_on(&tree));
    assert_eq!(r.config(&tree)["sets"][0]["state"], "approved");
}

#[test]
fn offers_and_cards_for_a_removed_worktree_are_withdrawn() {
    let r = rig("gone");
    let tree = r.worktree("w1", CHANGED);
    let raised = r.tick(std::slice::from_ref(&tree));
    assert_eq!(raised.len(), 1);
    r.asks.offer_set_up(&tree).expect("setup card");
    assert_eq!(r.open_cards(&tree), 1);
    std::fs::remove_dir_all(&tree).expect("remove");
    r.tick(std::slice::from_ref(&r.main));
    assert!(!r.open_offers().contains(&raised[0]));
    assert_eq!(r.open_cards(&tree), 0);
    let book = r.checks.offers.book();
    assert!(!book.offered.contains_key(&tree.display().to_string()));
}

#[test]
fn a_worktree_turned_off_stays_off_when_a_new_hash_is_copied() {
    let r = rig("off-new-hash");
    r.set_up(&r.main);
    let tree = r.worktree("w1", FILE);
    assert!(r.tick(std::slice::from_ref(&tree)).is_empty());
    assert!(r.gate_on(&tree));
    r.gate_off(&tree);
    with_checks(&r.main, CHANGED);
    r.set_up(&r.main);
    with_checks(&tree, CHANGED);
    r.tick(std::slice::from_ref(&tree));
    let config = r.config(&tree);
    assert_eq!(config["sets"][0]["state"], "approved", "{config}");
    assert!(!r.gate_on(&tree));
    let stop = r.checks.inherit(&tree);
    assert!(stop.is_empty(), "{stop:?}");
    assert!(!r.gate_on(&tree));
}

#[test]
fn copies_of_a_removed_worktree_are_deleted_and_the_users_own_are_kept() {
    let r = rig("gone-copies");
    r.set_up(&r.main);
    let tree = r.worktree("w1", FILE);
    assert!(r.tick(std::slice::from_ref(&tree)).is_empty());
    assert_eq!(r.rows_of(&tree).len(), 1);
    assert!(r.gate_on(&tree));
    let own = r.worktree("w2", CHANGED);
    r.set_up(&own);
    std::fs::remove_dir_all(&tree).expect("remove");
    std::fs::remove_dir_all(&own).expect("remove");
    r.tick(std::slice::from_ref(&r.main));
    assert!(r.rows_of(&tree).is_empty());
    let gates = r.checks.gate.settings.as_ref().expect("gate").all();
    assert!(!gates.contains_key(&tree.display().to_string()));
    assert_eq!(r.rows_of(&own).len(), 1);
    assert!(gates.contains_key(&own.display().to_string()));
    assert_eq!(r.rows_of(&r.main).len(), 1);
    assert!(r.gate_on(&r.main));
}

#[test]
fn a_copied_approval_is_never_a_source() {
    let r = rig("copy-source");
    r.set_up(&r.main);
    let tree = r.worktree("w1", FILE);
    assert!(r.tick(std::slice::from_ref(&tree)).is_empty());
    let approvals = r.checks.sets.approvals_ref().expect("approvals");
    approvals
        .remove(&r.main.display().to_string(), "fast")
        .expect("remove");
    assert!(r.checks.inherit(&r.main).is_empty());
    assert!(r.rows_of(&r.main).is_empty());
    let next = r.worktree("w2", FILE);
    assert_eq!(r.tick(std::slice::from_ref(&next)).len(), 1);
    assert!(r.rows_of(&next).is_empty());
    assert!(!r.gate_on(&next));
}

#[test]
fn reading_the_config_reports_a_reuse_and_writes_nothing() {
    let r = rig("read-only");
    r.set_up(&r.main);
    let tree = r.worktree("w1", FILE);
    let config = r.config(&tree);
    assert_eq!(config["sets"][0]["state"], "not_approved", "{config}");
    assert_eq!(
        config["sets"][0]["wouldReuseFrom"],
        json!(r.main.display().to_string())
    );
    assert!(r.rows_of(&tree).is_empty());
    assert!(!r.gate_on(&tree));
    assert!(r.tick(std::slice::from_ref(&tree)).is_empty());
    let config = r.config(&tree);
    assert_eq!(config["sets"][0]["state"], "approved");
    assert!(config["sets"][0].get("wouldReuseFrom").is_none());
}

#[test]
fn a_folder_claiming_another_worktrees_git_folder_still_asks() {
    let r = rig("fake");
    r.set_up(&r.main);
    let real = r.worktree("w1", CHANGED);
    let gitdir = r.main.join(".git").join("worktrees").join("w1");
    let fake = r.tmp.path("fake");
    std::fs::create_dir_all(&fake).expect("fake");
    std::fs::write(fake.join(".git"), format!("gitdir: {}\n", gitdir.display())).expect("dot git");
    with_checks(&fake, FILE);
    let fake = std::fs::canonicalize(&fake).expect("fake");
    let config = r.config(&fake);
    assert!(
        config["sets"][0].get("wouldReuseFrom").is_none(),
        "{config}"
    );
    assert_eq!(r.tick(std::slice::from_ref(&fake)).len(), 1);
    assert!(r.rows_of(&fake).is_empty());
    assert!(!r.gate_on(&fake));
    assert!(real.exists());
}
