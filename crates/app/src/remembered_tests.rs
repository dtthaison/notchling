use super::*;

use std::sync::{Arc, Mutex};

use serde_json::json;

use crate::testutil::Scratch;

#[derive(Default)]
pub struct Fake {
    pub data: Mutex<Option<Vec<u8>>>,
    pub foreign: Mutex<bool>,
    pub reads_denied: Mutex<bool>,
    pub writes_fail: Mutex<bool>,
    pub deletes_fail: Mutex<bool>,
    pub calls: Mutex<Vec<&'static str>>,
}

#[derive(Clone, Default)]
pub struct Shared(pub Arc<Fake>);

impl Shared {
    pub fn holding(list: &str) -> Shared {
        let item = Shared::default();
        *item.0.data.lock().unwrap() = Some(list.as_bytes().to_vec());
        item
    }

    pub fn text(&self) -> Option<String> {
        let data = self.0.data.lock().unwrap().clone();
        data.map(|d| String::from_utf8(d).unwrap())
    }

    fn call(&self, name: &'static str, fails: &Mutex<bool>) -> Result<(), KeychainError> {
        self.0.calls.lock().unwrap().push(name);
        if *fails.lock().unwrap() {
            return Err(KeychainError::Denied);
        }
        Ok(())
    }
}

impl ChoiceItem for Shared {
    fn read(&self) -> Result<Found, KeychainError> {
        self.call("read", &self.0.reads_denied)?;
        Ok(match self.0.data.lock().unwrap().clone() {
            None => Found::Absent,
            Some(_) if *self.0.foreign.lock().unwrap() => Found::Foreign,
            Some(data) => Found::Data(data),
        })
    }

    fn write(&self, data: &[u8]) -> Result<(), KeychainError> {
        self.call("write", &self.0.writes_fail)?;
        let mut held = self.0.data.lock().unwrap();
        if held.is_some() {
            return Err(KeychainError::Unsupported("updated in place"));
        }
        *held = Some(data.to_vec());
        Ok(())
    }

    fn delete(&self) -> Result<(), KeychainError> {
        self.call("delete", &self.0.deletes_fail)?;
        *self.0.data.lock().unwrap() = None;
        Ok(())
    }
}

pub fn set_up_file(scratch: &Scratch) -> PathBuf {
    let file = scratch.path().join("settings.json");
    let mut settings = Settings::open(&file).unwrap();
    for name in [FIRST_RUN_KEY, "vaultOn", "actingOn"] {
        settings.set_unchecked(name, json!(true)).unwrap();
    }
    file
}

pub fn started(item: &Shared, file: &Path) -> (ItemStore, Loaded) {
    let mut store = ItemStore::new(Box::new(item.clone()), file.to_path_buf(), true);
    let loaded = store.load();
    (store, loaded)
}

fn on(areas: &[Area]) -> BTreeSet<Area> {
    areas.iter().copied().collect()
}

#[test]
fn the_old_file_keys_are_never_read_and_go_when_a_choice_is_saved() {
    let scratch = Scratch::new("kept-old");
    let file = set_up_file(&scratch);
    let (mut store, loaded) = started(&Shared::default(), &file);
    assert_eq!(loaded.on, on(&[]), "the file's keys count for nothing");
    assert_eq!(loaded.ask, Some(Ask::Moved));
    store.set(Area::Accounts, true);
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
    let (mut first, _) = started(&item, &file);
    first.set(Area::Vault, true);
    first.set(Area::Bridge, true);
    let (mut next, loaded) = started(&item, &file);
    assert_eq!(loaded.on, on(&[Area::Bridge, Area::Vault]));
    assert_eq!(loaded.ask, None);
    next.set(Area::Vault, false);
    assert_eq!(item.text().as_deref(), Some(r#"["bridge"]"#));
    assert_eq!(next.memory(), Memory::Kept);
}

#[test]
fn a_change_that_changes_nothing_leaves_the_item_alone() {
    let scratch = Scratch::new("kept-same");
    let item = Shared::holding(r#"["vault"]"#);
    let (mut store, _) = started(&item, &set_up_file(&scratch));
    store.set(Area::Vault, true);
    store.set(Area::Bots, false);
    assert_eq!(*item.0.calls.lock().unwrap(), ["read"]);
}

#[test]
fn an_answer_of_no_is_kept_so_it_asks_only_once() {
    let scratch = Scratch::new("kept-no");
    let file = set_up_file(&scratch);
    let item = Shared::default();
    started(&item, &file).0.answered(&[]);
    assert_eq!(item.text().as_deref(), Some("[]"));
    assert_eq!(started(&item, &file).1.ask, None);
}

#[test]
fn a_new_install_is_never_asked() {
    let scratch = Scratch::new("kept-new");
    let file = scratch.path().join("settings.json");
    let item = Shared::default();
    assert_eq!(started(&item, &file).1.ask, None);
    assert_eq!(item.text().as_deref(), Some("[]"));
    assert_eq!(started(&item, &set_up_file(&scratch)).1.ask, None);
}

#[test]
fn an_item_that_worked_and_then_is_refused_is_asked_about_again_once() {
    let scratch = Scratch::new("kept-worked");
    let file = set_up_file(&scratch);
    let item = Shared::default();
    started(&item, &file).0.answered(&[Area::Vault]);
    assert_eq!(started(&item, &file).1.on, on(&[Area::Vault]));
    *item.0.foreign.lock().unwrap() = true;
    let (mut store, loaded) = started(&item, &file);
    assert!(matches!(loaded.ask, Some(Ask::Unreadable(_))));
    assert_eq!(loaded.on, on(&[]));
    store.answered(&[Area::Bots]);
    assert_eq!(started(&item, &file).1, Loaded::default());
}
