use super::{item_id, Offers, ITEM_PREFIX, OFFERS_FILE};
use crate::acting_ops_tests::FakeRoom;
use crate::checks_asks::ChecksAsks;
use crate::checks_ops::ChecksOps;
use crate::consent_ops::ConsentOps;
use crate::consent_testkit::{agent_caller, app_caller, consent};
use crate::inbox_ops::InboxOps;
use crate::limits_ops_tests::TempDir;
use crate::op_group::OpGroup;
use notchling_engine::consent::{CHECKS_APPROVE, CHECKS_SETUP};
use notchling_engine::inbox::{ActionId, State};
use notchling_events::MemorySink;
use notchling_local_api::{ops, OpSpec};
use serde_json::{json, Value};
use std::path::PathBuf;
use std::sync::Arc;

const FILE: &str = r#"{"version":1,"sets":{"fast":{"budgetSeconds":20,"steps":[{"id":"ok","run":["/bin/echo","hi"]}]}},"env":{"pass":["PATH"]}}"#;
const CHANGED: &str = r#"{"version":1,"sets":{"fast":{"budgetSeconds":20,"steps":[{"id":"ok","run":["/bin/echo","bye"]}]}},"env":{"pass":["PATH"]}}"#;

struct Rig {
    consent: Arc<ConsentOps>,
    checks: Arc<ChecksOps>,
    asks: Arc<ChecksAsks>,
    inbox: Arc<InboxOps>,
    project: PathBuf,
    data: PathBuf,
    tmp: TempDir,
}

impl Drop for Rig {
    fn drop(&mut self) {
        self.consent.close();
    }
}

fn rig(tag: &str) -> Rig {
    let tmp = TempDir::new(&format!("checks-offers-{tag}"));
    let project = tmp.path("project");
    std::fs::create_dir_all(project.join(".notchling")).ok();
    std::fs::write(project.join(".notchling/checks.json"), FILE).ok();
    let project = std::fs::canonicalize(&project).unwrap_or(project);
    let data = tmp.path("data");
    std::fs::create_dir_all(&data).ok();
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
        project,
        data,
        tmp,
    }
}

impl Rig {
    fn path(&self) -> String {
        self.project.display().to_string()
    }

    fn tick(&self) -> Vec<String> {
        self.asks.offer_tick(std::slice::from_ref(&self.project))
    }

    fn open_offers(&self) -> Vec<String> {
        self.inbox
            .items()
            .into_iter()
            .filter(|i| i.id.starts_with(ITEM_PREFIX) && i.state == State::Open)
            .map(|i| i.id)
            .collect()
    }

    fn set_up(&self) {
        let config = self
            .checks
            .call(
                &app_caller(),
                ops::CHECKS_CONFIG_GET,
                &json!({"path": self.path()}),
            )
            .expect("config");
        let hash = config["sets"][0]["hash"].clone();
        self.checks
            .call(
                &app_caller(),
                ops::CHECKS_CONFIG_APPROVE,
                &json!({"path": self.path(), "set": "fast", "hash": hash}),
            )
            .expect("approve");
        self.checks
            .call(
                &app_caller(),
                ops::CHECKS_GATE_SET,
                &json!({"path": self.path(), "on": true}),
            )
            .expect("gate on");
    }

    fn setup_cards(&self) -> Vec<notchling_engine::consent::Consent> {
        let target = format!("{}#setup", self.path());
        self.consent
            .store()
            .open_rows()
            .unwrap_or_default()
            .into_iter()
            .filter(|r| r.kind == CHECKS_APPROVE || r.kind == CHECKS_SETUP)
            .filter(|r| r.target == target && r.state.open())
            .collect()
    }

    fn list(&self) -> Value {
        self.asks
            .call(&agent_caller(), ops::CHECKS_OFFERS_LIST, &json!({}))
            .expect("list")
    }
}

#[test]
fn a_project_is_offered_once_per_file_hash() {
    let r = rig("once");
    let first = r.tick();
    assert_eq!(first.len(), 1, "{first:?}");
    assert!(first[0].starts_with(ITEM_PREFIX));
    assert!(r.tick().is_empty());
    assert!(r.tick().is_empty());
    assert_eq!(r.open_offers(), first);
    let item = r
        .inbox
        .items()
        .into_iter()
        .find(|i| i.id == first[0])
        .unwrap_or_default();
    assert!(item.title.contains("project"), "{}", item.title);
    let actions: Vec<ActionId> = item.actions.iter().map(|a| a.id).collect();
    assert_eq!(actions, [ActionId::Choice1, ActionId::Choice2]);
}

#[test]
fn a_subfolder_of_the_project_finds_the_same_offer() {
    let r = rig("sub");
    let sub = r.project.join("src");
    std::fs::create_dir_all(&sub).ok();
    let first = r.asks.offer_tick(&[sub.clone(), r.project.clone()]);
    assert_eq!(first.len(), 1, "{first:?}");
    assert!(r.asks.offer_tick(&[sub]).is_empty());
}

#[test]
fn not_now_hides_the_offer_until_the_file_changes() {
    let r = rig("not-now");
    let first = r.tick();
    assert_eq!(first.len(), 1);
    r.inbox
        .decide(&first[0], ActionId::Choice2, "mac")
        .expect("not now");
    assert!(r.open_offers().is_empty());
    assert!(r.tick().is_empty());
    let kept = Offers::new(Some(&r.data)).book();
    assert_eq!(
        kept.declined.get(&r.path()).map(|m| m.item.clone()),
        Some(first[0].clone())
    );
    assert!(r.data.join(OFFERS_FILE).is_file());
    std::fs::write(r.project.join(".notchling/checks.json"), CHANGED).ok();
    let again = r.tick();
    assert_eq!(again.len(), 1, "{again:?}");
    assert_ne!(again, first);
    assert_eq!(r.open_offers(), again);
}

#[test]
fn a_new_hash_replaces_an_open_offer() {
    let r = rig("replace");
    let first = r.tick();
    std::fs::write(r.project.join(".notchling/checks.json"), CHANGED).ok();
    let again = r.tick();
    assert_eq!(again.len(), 1);
    assert_ne!(again, first);
    assert_eq!(r.open_offers(), again);
}

#[test]
fn a_set_up_project_is_never_offered() {
    let r = rig("set-up");
    r.set_up();
    assert!(r.tick().is_empty());
    assert!(r.open_offers().is_empty());
}

#[test]
fn an_offer_is_withdrawn_once_the_project_is_set_up() {
    let r = rig("withdrawn");
    assert_eq!(r.tick().len(), 1);
    r.set_up();
    assert!(r.tick().is_empty());
    assert!(r.open_offers().is_empty());
}

#[test]
fn a_project_without_checks_is_offered_only_where_its_file_can_be_written() {
    let r = rig("no-file");
    r.checks.offers.set_temp_roots(Vec::new());
    let bare = r.tmp.path("bare");
    std::fs::create_dir_all(&bare).unwrap();
    std::fs::write(bare.join("go.mod"), "module bare\n").unwrap();
    let bare = std::fs::canonicalize(&bare).unwrap_or(bare);
    let offered = r.asks.offer_tick(&[bare]).len();
    assert_eq!(offered, usize::from(cfg!(unix)));
}

#[test]
fn a_folder_without_checks_json_is_never_offered() {
    let r = rig("plain");
    let plain = r.tmp.path("plain");
    std::fs::create_dir_all(plain.join(".notchling")).ok();
    assert!(r.asks.offer_tick(&[plain]).is_empty());
    assert!(r
        .asks
        .offer_tick(&[PathBuf::from("relative/folder")])
        .is_empty());
    assert!(r.open_offers().is_empty());
}

#[test]
fn nothing_is_offered_while_a_setup_card_is_open() {
    let r = rig("card-open");
    r.asks
        .call(
            &agent_caller(),
            ops::CHECKS_SETUP_REQUEST,
            &json!({"path": r.path(), "reason": "keep main green"}),
        )
        .expect("setup card");
    assert_eq!(r.setup_cards().len(), 1);
    assert!(r.tick().is_empty());
    assert!(r.open_offers().is_empty());
}

#[test]
fn set_up_opens_one_setup_card_under_notchlings_own_name() {
    let r = rig("set-up-card");
    let first = r.tick();
    r.inbox
        .decide(&first[0], ActionId::Choice1, "mac")
        .expect("set up");
    let cards = r.setup_cards();
    assert_eq!(cards.len(), 1);
    assert_eq!(cards[0].kind, CHECKS_SETUP);
    assert_eq!(cards[0].change["action"], "setup_parts");
    assert!(
        cards[0]
            .session
            .as_deref()
            .is_some_and(|s| s.starts_with("notchling-checks:")),
        "{:?}",
        cards[0].session
    );
    assert!(r.asks.offer_set_up(&r.project).is_ok());
    assert_eq!(r.setup_cards().len(), 1);
    assert!(r.tick().is_empty());
}

#[test]
fn the_list_shows_open_offers_and_what_each_lacks() {
    let r = rig("list");
    assert_eq!(
        r.asks.spec(ops::CHECKS_OFFERS_LIST),
        Some(OpSpec::AGENT_READ)
    );
    assert_eq!(r.list()["offers"], json!([]));
    let first = r.tick();
    let listed = r.list();
    let offers = listed["offers"].as_array().cloned().unwrap_or_default();
    assert_eq!(offers.len(), 1, "{listed}");
    assert_eq!(offers[0]["project"], json!(r.path()));
    assert_eq!(offers[0]["item"], json!(first[0]));
    assert_eq!(offers[0]["missing"]["sets"], json!(["fast"]));
    assert_eq!(offers[0]["missing"]["gate"], json!(true));
    r.inbox
        .decide(&first[0], ActionId::Choice2, "mac")
        .expect("not now");
    assert_eq!(r.list()["offers"], json!([]));
}

#[test]
fn the_item_id_names_the_project_the_hash_and_the_raise() {
    let a = item_id("/a", &"0".repeat(64), 1);
    let b = item_id("/a", &"1".repeat(64), 1);
    let c = item_id("/b", &"0".repeat(64), 1);
    let d = item_id("/a", &"0".repeat(64), 2);
    assert!(a.starts_with(ITEM_PREFIX));
    assert_ne!(a, b);
    assert_ne!(a, c);
    assert_ne!(a, d);
}

#[test]
fn an_unanswered_offer_comes_back_after_a_restart() {
    let r = rig("restart");
    let first = r.tick();
    assert_eq!(first.len(), 1);
    r.inbox.flush();
    r.inbox.load();
    assert!(r.open_offers().is_empty());
    let again = r.tick();
    assert_eq!(again.len(), 1, "{again:?}");
    assert_ne!(again, first);
    assert_eq!(r.open_offers(), again);
    assert!(r.tick().is_empty());
    let kept = Offers::new(Some(&r.data)).book();
    assert_eq!(
        kept.offered.get(&r.path()).map(|m| m.item.clone()),
        Some(again[0].clone())
    );
}

#[test]
fn a_withdrawn_offer_comes_back_while_setup_is_missing() {
    let r = rig("withdrawn-back");
    let first = r.tick();
    r.inbox.withdraw(&first[0]);
    let again = r.tick();
    assert_eq!(again.len(), 1, "{again:?}");
    assert_ne!(again, first);
    assert_eq!(r.open_offers(), again);
}

#[test]
fn a_file_changed_back_is_offered_again() {
    let r = rig("a-b-a");
    let config = r.project.join(".notchling/checks.json");
    let first = r.tick();
    std::fs::write(&config, CHANGED).ok();
    let second = r.tick();
    std::fs::write(&config, FILE).ok();
    let third = r.tick();
    assert_eq!(third.len(), 1, "{third:?}");
    assert_ne!(third, first);
    assert_ne!(third, second);
    assert_eq!(r.open_offers(), third);
}

#[cfg(unix)]
#[test]
fn a_linked_checks_json_is_never_offered() {
    let r = rig("linked-file");
    let real = r.tmp.path("elsewhere.json");
    std::fs::write(&real, FILE).ok();
    let config = r.project.join(".notchling/checks.json");
    std::fs::remove_file(&config).ok();
    std::os::unix::fs::symlink(&real, &config).expect("link");
    assert!(r.tick().is_empty());
    assert!(r.open_offers().is_empty());
    assert_eq!(r.list()["offers"], json!([]));
}

#[cfg(unix)]
#[test]
fn a_linked_notchling_folder_is_never_offered() {
    let r = rig("linked-dir");
    let real = r.tmp.path("elsewhere");
    std::fs::create_dir_all(&real).ok();
    std::fs::write(real.join("checks.json"), FILE).ok();
    std::fs::remove_dir_all(r.project.join(".notchling")).ok();
    std::os::unix::fs::symlink(&real, r.project.join(".notchling")).expect("link");
    assert!(r.tick().is_empty());
    assert!(r.open_offers().is_empty());
}

#[test]
fn a_project_set_up_and_then_turned_off_is_not_offered_again() {
    let r = rig("set-up-then-off");
    assert_eq!(r.tick().len(), 1);
    r.set_up();
    assert!(r.tick().is_empty());
    r.checks
        .call(
            &app_caller(),
            ops::CHECKS_GATE_SET,
            &json!({"path": r.path(), "on": false}),
        )
        .expect("gate off");
    assert!(r.tick().is_empty());
    assert!(r.open_offers().is_empty());
}

#[test]
fn set_up_marks_the_file_dealt_with_so_a_pruned_item_is_not_offered_again() {
    let r = rig("set-up-dealt");
    let first = r.tick();
    r.inbox
        .decide(&first[0], ActionId::Choice1, "mac")
        .expect("set up");
    let kept = Offers::new(Some(&r.data)).book();
    let mark = kept.declined.get(&r.path()).expect("set up is recorded");
    assert_eq!(mark.item, first[0]);
}

#[test]
fn a_project_set_up_after_a_restart_and_then_turned_off_is_not_offered_again() {
    let r = rig("restart-set-up-off");
    assert_eq!(r.tick().len(), 1);
    r.inbox.flush();
    r.inbox.load();
    r.set_up();
    assert!(r.tick().is_empty());
    r.checks
        .call(
            &app_caller(),
            ops::CHECKS_GATE_SET,
            &json!({"path": r.path(), "on": false}),
        )
        .expect("gate off");
    assert!(r.tick().is_empty());
}

#[test]
fn an_offer_pressed_while_notchling_is_stopping_says_why() {
    use crate::inbox_ops::Responder;
    let answer = super::OfferAnswer {
        asks: std::sync::Weak::new(),
        root: PathBuf::from("app"),
        hash: Default::default(),
        why: Default::default(),
    };
    let pressed = answer.answered(&Default::default(), ActionId::Choice1);
    assert!(!pressed);
    assert_eq!(
        answer.refusal_note().as_deref(),
        Some(notchling_locale::inbox::refused_stopping())
    );
}
