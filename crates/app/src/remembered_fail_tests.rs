use super::tests::{set_up_file, started, Shared};
use super::*;

use crate::testutil::Scratch;

const DATA: &str = "Library/Application Support/Notchling";

fn fails(flag: &std::sync::Mutex<bool>, on: bool) {
    *flag.lock().unwrap() = on;
}

#[test]
fn an_off_that_cannot_be_written_leaves_no_item_that_says_on() {
    let scratch = Scratch::new("fail-off");
    let item = Shared::holding(r#"["vault"]"#);
    let (mut store, _) = started(&item, &set_up_file(&scratch));
    fails(&item.0.writes_fail, true);
    store.set(Area::Vault, false);
    assert_eq!(item.text(), None);
    assert_eq!(store.memory(), Memory::Kept, "nothing is on to forget");
}

#[test]
fn an_off_the_keychain_refuses_says_the_switch_may_come_back() {
    let scratch = Scratch::new("fail-off-both");
    let item = Shared::holding(r#"["bots","vault"]"#);
    let (mut store, _) = started(&item, &set_up_file(&scratch));
    fails(&item.0.deletes_fail, true);
    store.set(Area::Vault, false);
    assert_eq!(store.memory(), Memory::OffMayReturn);
    store.set(Area::Machines, true);
    assert_eq!(store.memory(), Memory::OffMayReturn, "it still says vault");
    fails(&item.0.deletes_fail, false);
    store.set(Area::Accounts, true);
    assert_eq!(store.memory(), Memory::Kept);
    assert_eq!(
        item.text().as_deref(),
        Some(r#"["accounts","machines","bots"]"#)
    );
}

#[test]
fn an_off_over_an_item_this_copy_refuses_deletes_it() {
    for denied in [false, true] {
        let scratch = Scratch::new("fail-off-refused");
        let item = Shared::holding(r#"["vault"]"#);
        fails(&item.0.foreign, true);
        fails(&item.0.reads_denied, denied);
        let (mut store, loaded) = started(&item, &set_up_file(&scratch));
        assert!(loaded.on.is_empty());
        store.set(Area::Vault, false);
        assert_eq!(item.text(), None, "denied: {denied}");
    }
}

#[test]
fn one_failed_write_costs_no_choice_once_writes_work_again() {
    let scratch = Scratch::new("fail-on");
    let item = Shared::holding(r#"["bots"]"#);
    let (mut store, _) = started(&item, &set_up_file(&scratch));
    fails(&item.0.writes_fail, true);
    store.set(Area::Vault, true);
    assert_eq!(store.memory(), Memory::NotKept);
    fails(&item.0.writes_fail, false);
    store.set(Area::Accounts, true);
    assert_eq!(store.memory(), Memory::Kept);
    assert_eq!(
        item.text().as_deref(),
        Some(r#"["accounts","vault","bots"]"#)
    );
}

#[test]
fn a_question_whose_item_is_refused_again_is_not_asked_a_third_time() {
    let scratch = Scratch::new("fail-loop");
    let file = set_up_file(&scratch);
    let item = Shared::holding(r#"["bots"]"#);
    fails(&item.0.foreign, true);
    let (mut store, loaded) = started(&item, &file);
    assert!(matches!(loaded.ask, Some(Ask::Unreadable(why)) if !why.is_empty()));
    store.answered(&[Area::Accounts]);
    for start in 0..3 {
        let (store, loaded) = started(&item, &file);
        assert_eq!(loaded, Loaded::default(), "start {start}");
        assert_eq!(store.memory(), Memory::NotKept, "start {start}");
    }
}

#[test]
fn an_answer_that_cannot_be_saved_is_not_asked_for_at_every_start() {
    let scratch = Scratch::new("fail-answer");
    let file = set_up_file(&scratch);
    let item = Shared::default();
    let (mut store, loaded) = started(&item, &file);
    assert_eq!(loaded.ask, Some(Ask::Moved));
    fails(&item.0.writes_fail, true);
    store.answered(&[Area::Vault]);
    assert_eq!(store.memory(), Memory::NotKept);
    let (store, loaded) = started(&item, &file);
    assert_eq!(loaded, Loaded::default());
    assert_eq!(store.memory(), Memory::NotKept);
}

#[test]
fn a_build_no_team_signed_asks_nothing_keeps_nothing_and_still_deletes_on_an_off() {
    let scratch = Scratch::new("fail-ad-hoc");
    let item = Shared::holding(r#"["vault"]"#);
    let file = set_up_file(&scratch);
    let mut store = ItemStore::new(Box::new(item.clone()), file, false);
    assert_eq!(store.load(), Loaded::default());
    store.set(Area::Bots, true);
    store.answered(&[Area::Bots]);
    assert!(item.0.calls.lock().unwrap().is_empty());
    store.set(Area::Vault, false);
    store.set(Area::Bots, true);
    assert_eq!(*item.0.calls.lock().unwrap(), ["delete"]);
    assert_eq!(store.memory(), Memory::NotKept);
}

#[test]
fn with_no_store_at_all_settings_is_told() {
    let mut store = NoStore;
    store.set(Area::Vault, true);
    assert_eq!(store.load(), Loaded::default());
    assert_eq!(store.memory(), Memory::NotKept);
}

#[test]
fn only_the_bundled_app_over_the_accounts_own_folder_gets_the_item() {
    let scratch = Scratch::new("fail-bundle");
    let home = scratch.path().join("home");
    let root = DataRoot {
        data_dir: home.join(DATA),
        fixture: None,
        ..DataRoot::fixture(&home)
    };
    let bundled = home.join("Applications/Notchling.app/Contents/MacOS/notchling");
    let loose = home.join("target/debug/notchling");
    let allowed = |root: &DataRoot, exe: &Path| real_item_allowed(root, Some(&home), Some(exe));
    assert!(allowed(&root, &bundled));
    assert!(!allowed(&root, &loose));
    let dev = DataRoot {
        data_dir: home.join("dev-home").join(DATA),
        ..root.clone()
    };
    assert!(!allowed(&dev, &bundled));
    let fixture = DataRoot {
        fixture: Some(home.clone()),
        ..root.clone()
    };
    assert!(!allowed(&fixture, &bundled));
    assert!(!real_item_allowed(&root, None, Some(&bundled)));
}

#[test]
fn a_not_now_that_leaves_the_old_list_says_a_switch_may_come_back() {
    let scratch = Scratch::new("fail-not-now");
    let item = Shared::holding(r#"["vault"]"#);
    fails(&item.0.reads_denied, true);
    let (mut store, loaded) = started(&item, &set_up_file(&scratch));
    assert!(matches!(loaded.ask, Some(Ask::Unreadable(_))));
    fails(&item.0.deletes_fail, true);
    store.answered(&[]);
    assert_eq!(store.memory(), Memory::OffMayReturn);
}
