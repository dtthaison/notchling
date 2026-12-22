use super::*;

use std::sync::atomic::{AtomicBool, Ordering};

use serde_json::json;

use crate::testutil::Scratch;

const DATA: &str = "Library/Application Support/Notchling";

#[derive(Default)]
struct Fake {
    data: Mutex<Option<Vec<u8>>>,
    writes_fail: AtomicBool,
    deletes_fail: AtomicBool,
    reads_denied: AtomicBool,
}

#[derive(Clone, Default)]
struct Shared(Arc<Fake>);

impl Shared {
    fn text(&self) -> Option<String> {
        let data = self.0.data.lock().unwrap().clone();
        data.map(|d| String::from_utf8(d).unwrap())
    }
}

impl VaultKeychain for Shared {
    fn read(&self) -> Result<Option<Vec<u8>>, KeychainError> {
        if self.0.reads_denied.load(Ordering::SeqCst) {
            return Err(KeychainError::Denied);
        }
        Ok(self.0.data.lock().unwrap().clone())
    }

    fn write(&self, data: &[u8]) -> Result<(), KeychainError> {
        let mut held = self.0.data.lock().unwrap();
        if self.0.writes_fail.load(Ordering::SeqCst) {
            return Err(KeychainError::Denied);
        }
        if held.is_some() {
            return Err(KeychainError::Unsupported("updated in place"));
        }
        *held = Some(data.to_vec());
        Ok(())
    }
}

impl ChoiceItem for Shared {
    fn delete(&self) -> Result<(), KeychainError> {
        if self.0.deletes_fail.load(Ordering::SeqCst) {
            return Err(KeychainError::Denied);
        }
        *self.0.data.lock().unwrap() = None;
        Ok(())
    }
}

fn store(item: &Shared, scratch: &Scratch, set_up: bool) -> ItemStore {
    let file = scratch.path().join("settings.json");
    if set_up {
        let mut settings = Settings::open(&file).unwrap();
        settings.set_unchecked(FIRST_RUN_KEY, json!(true)).unwrap();
    }
    ItemStore::new(Box::new(item.clone()), file)
}

#[test]
fn an_off_that_cannot_be_saved_deletes_the_item() {
    let scratch = Scratch::new("fail-off");
    let item = Shared::default();
    let kept = store(&item, &scratch, true);
    kept.set(Area::Vault, true).unwrap();
    item.0.writes_fail.store(true, Ordering::SeqCst);
    assert!(kept.set(Area::Vault, false).is_err());
    assert_eq!(item.text(), None);
    assert!(!kept.unsaved());
}

#[test]
fn an_off_that_cannot_be_saved_or_deleted_is_said() {
    let scratch = Scratch::new("fail-off-both");
    let item = Shared::default();
    let kept = store(&item, &scratch, true);
    kept.set(Area::Vault, true).unwrap();
    item.0.writes_fail.store(true, Ordering::SeqCst);
    item.0.deletes_fail.store(true, Ordering::SeqCst);
    assert!(kept.set(Area::Vault, false).is_err());
    assert!(kept.unsaved());
}

#[test]
fn an_off_while_the_item_is_refused_deletes_it() {
    let scratch = Scratch::new("fail-off-denied");
    let item = Shared::default();
    store(&item, &scratch, true).set(Area::Vault, true).unwrap();
    item.0.reads_denied.store(true, Ordering::SeqCst);
    let kept = store(&item, &scratch, true);
    assert!(!kept.get(Area::Vault));
    let _ = kept.set(Area::Vault, false);
    assert_eq!(item.text(), None);
}

#[test]
fn an_on_that_cannot_be_saved_is_said() {
    let scratch = Scratch::new("fail-on");
    let item = Shared::default();
    let kept = store(&item, &scratch, true);
    item.0.writes_fail.store(true, Ordering::SeqCst);
    assert!(kept.set(Area::Vault, true).is_err());
    assert!(kept.unsaved());
}

#[test]
fn the_answer_replaces_a_denied_item_so_it_is_not_asked_again() {
    let scratch = Scratch::new("fail-denied-answer");
    let item = Shared::default();
    *item.0.data.lock().unwrap() = Some(br#"["bots"]"#.to_vec());
    item.0.reads_denied.store(true, Ordering::SeqCst);
    let kept = store(&item, &scratch, true);
    assert!(matches!(kept.ask(), Some(Ask::Unreadable(_))));
    let _ = kept.set(Area::Vault, true);
    kept.answered(&[Area::Accounts]);
    assert_eq!(item.text().as_deref(), Some(r#"["accounts","vault"]"#));
    item.0.reads_denied.store(false, Ordering::SeqCst);
    assert_eq!(store(&item, &scratch, true).ask(), None);
}

#[test]
fn a_first_run_saves_an_empty_list_so_a_new_user_is_never_asked() {
    let scratch = Scratch::new("fail-first-run");
    let item = Shared::default();
    let first = store(&item, &scratch, false);
    assert!(!first.get(Area::Vault));
    assert_eq!(first.ask(), None);
    assert_eq!(item.text().as_deref(), Some("[]"));
    assert_eq!(store(&item, &scratch, true).ask(), None);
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
