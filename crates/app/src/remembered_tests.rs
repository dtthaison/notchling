use super::*;

use std::sync::atomic::{AtomicUsize, Ordering};

use serde_json::json;

use crate::testutil::Scratch;

#[derive(Default)]
struct Fake {
    data: Mutex<Option<Vec<u8>>>,
    refuse: Option<KeychainError>,
    calls: AtomicUsize,
}

#[derive(Clone, Default)]
struct Shared(Arc<Fake>);

impl VaultKeychain for Shared {
    fn read(&self) -> Result<Option<Vec<u8>>, KeychainError> {
        self.0.calls.fetch_add(1, Ordering::SeqCst);
        match &self.0.refuse {
            Some(e) => Err(e.clone()),
            None => Ok(self.0.data.lock().unwrap().clone()),
        }
    }

    fn write(&self, data: &[u8]) -> Result<(), KeychainError> {
        self.0.calls.fetch_add(1, Ordering::SeqCst);
        *self.0.data.lock().unwrap() = Some(data.to_vec());
        Ok(())
    }
}

fn set_up_file(scratch: &Scratch) -> PathBuf {
    let file = scratch.path().join("settings.json");
    let mut settings = Settings::open(&file).unwrap();
    for name in [FIRST_RUN_KEY, "vaultOn", "actingOn"] {
        settings.set_unchecked(name, json!(true)).unwrap();
    }
    file
}

fn store(item: &Shared, file: &std::path::Path) -> ItemStore {
    ItemStore::new(Box::new(item.clone()), file.to_path_buf())
}

#[test]
fn the_old_file_keys_are_never_read_and_go_when_a_choice_is_saved() {
    let scratch = Scratch::new("kept-old");
    let file = set_up_file(&scratch);
    let item = Shared::default();
    let kept = store(&item, &file);
    for area in Area::ALL {
        assert!(!kept.get(area), "{area:?} came from the file");
    }
    assert_eq!(kept.ask(), Some(Ask::Moved));
    kept.set(Area::Accounts, true).unwrap();
    let settings = Settings::open(&file).unwrap();
    assert_eq!(settings.raw("vaultOn"), None);
    assert_eq!(settings.raw("actingOn"), None);
    assert_eq!(settings.raw(FIRST_RUN_KEY), Some(&json!(true)));
}

#[test]
fn a_saved_choice_is_read_back_and_turning_it_off_removes_it() {
    let scratch = Scratch::new("kept-round");
    let file = set_up_file(&scratch);
    let item = Shared::default();
    let first = store(&item, &file);
    first.set(Area::Vault, true).unwrap();
    first.set(Area::Bridge, true).unwrap();
    let next = store(&item, &file);
    assert!(next.get(Area::Vault) && next.get(Area::Bridge));
    assert_eq!(next.ask(), None);
    next.set(Area::Vault, false).unwrap();
    assert!(!store(&item, &file).get(Area::Vault));
    assert_eq!(
        item.0.data.lock().unwrap().as_deref(),
        Some(br#"["bridge"]"#.as_slice())
    );
}

#[test]
fn a_refused_item_is_asked_for_once_and_says_why() {
    let scratch = Scratch::new("kept-refused");
    let file = set_up_file(&scratch);
    let item = Shared(Arc::new(Fake {
        refuse: Some(KeychainError::Denied),
        ..Fake::default()
    }));
    let kept = store(&item, &file);
    for area in Area::ALL {
        assert!(!kept.get(area));
    }
    assert!(kept.set(Area::Vault, true).is_err());
    kept.answered();
    assert!(matches!(kept.ask(), Some(Ask::Unreadable(why)) if !why.is_empty()));
    assert_eq!(item.0.calls.load(Ordering::SeqCst), 1);
}

#[test]
fn an_answer_of_no_is_kept_so_it_asks_only_once() {
    let scratch = Scratch::new("kept-no");
    let file = set_up_file(&scratch);
    let item = Shared::default();
    let kept = store(&item, &file);
    kept.answered();
    assert_eq!(store(&item, &file).ask(), None);
}

#[test]
fn a_new_install_is_not_asked() {
    let scratch = Scratch::new("kept-new");
    let file = scratch.path().join("settings.json");
    assert_eq!(store(&Shared::default(), &file).ask(), None);
}

#[test]
fn another_folder_never_gets_the_item() {
    let scratch = Scratch::new("kept-elsewhere");
    let fixture = DataRoot::fixture(scratch.path());
    assert!(!is_the_real_folder(&fixture));
    let elsewhere = DataRoot {
        fixture: None,
        ..fixture
    };
    assert!(!is_the_real_folder(&elsewhere));
}

#[test]
fn the_file_store_keeps_its_choice_where_it_did() {
    let scratch = Scratch::new("kept-file");
    let file = scratch.path().join("settings.json");
    let choice = FileStore { file: file.clone() };
    assert!(!choice.get(Area::Vault));
    choice.set(Area::Vault, true).unwrap();
    assert!(FileStore { file: file.clone() }.get(Area::Vault));
    assert!(!choice.get(Area::Accounts));
    let kept = Settings::open(&file).unwrap();
    assert_eq!(kept.raw("vaultOn"), Some(&json!(true)));
    choice.set(Area::Vault, false).unwrap();
    assert!(!choice.get(Area::Vault));
}
