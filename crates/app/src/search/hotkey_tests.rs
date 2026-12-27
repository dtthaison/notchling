use std::cell::RefCell;
use std::rc::Rc;

use serde_json::json;

use super::*;
use crate::search::shortcut::SEARCH_DEFAULT;

#[derive(Default)]
struct System {
    held: Rc<RefCell<Vec<(Slot, String)>>>,
    refused: Vec<&'static str>,
}

struct Fake {
    held: Rc<RefCell<Vec<(Slot, String)>>>,
    entry: (Slot, String),
}

impl Registration for Fake {}

impl Drop for Fake {
    fn drop(&mut self) {
        let mut held = self.held.borrow_mut();
        if let Some(at) = held.iter().position(|e| *e == self.entry) {
            held.remove(at);
        }
    }
}

impl System {
    fn register(&self) -> impl FnMut(Slot, Shortcut) -> Result<Box<dyn Registration>, String> + '_ {
        |slot, key| {
            if self.refused.iter().any(|refused| *refused == key.label()) {
                return Err(format!("{} is already used.", key.label()));
            }
            let entry = (slot, key.label());
            self.held.borrow_mut().push(entry.clone());
            Ok(Box::new(Fake {
                held: self.held.clone(),
                entry,
            }) as Box<dyn Registration>)
        }
    }

    fn registered(&self) -> Vec<(Slot, String)> {
        let mut held = self.held.borrow().clone();
        held.sort_by_key(|(slot, _)| *slot == Slot::Inbox);
        held
    }
}

fn on(text: &str) -> Setting {
    Setting::parse(text).expect("a shortcut")
}

fn started(system: &System, search: Setting, inbox: Setting) -> HotKeys {
    let mut keys = HotKeys::default();
    keys.start(Slot::Search, search, &mut system.register());
    keys.start(Slot::Inbox, inbox, &mut system.register());
    keys
}

fn defaults(system: &System) -> HotKeys {
    started(
        system,
        Slot::Search.default_setting(),
        Slot::Inbox.default_setting(),
    )
}

#[test]
fn without_an_implementation_registering_says_why() {
    let key = NoHotKey(SEARCH_DEFAULT);
    assert_eq!(key.label(), "⌃⌥P");
    let err = key.register(Box::new(|| {})).err();
    assert_eq!(err.as_deref(), Some(NO_HOT_KEY));
}

#[test]
fn every_system_names_the_key_it_was_given() {
    let other = Shortcut::parse("alt+space").expect("a shortcut");
    for (shortcut, label) in [(SEARCH_DEFAULT, "⌃⌥P"), (other, "⌥Space")] {
        let key = for_system(shortcut).expect("a key for this system");
        assert_eq!(key.label(), label);
    }
}

#[test]
fn both_shortcuts_are_held_in_one_list_and_one_can_be_removed() {
    let system = System::default();
    let mut keys = defaults(&system);
    assert_eq!(
        system.registered(),
        [
            (Slot::Search, "⌃⌥P".to_owned()),
            (Slot::Inbox, "⌃⌥I".to_owned())
        ]
    );
    keys.set(Slot::Inbox, Setting::Off, &mut system.register())
        .expect("removed");
    assert_eq!(system.registered(), [(Slot::Search, "⌃⌥P".to_owned())]);
    assert_eq!(keys.active(Slot::Inbox), Setting::Off);
}

#[test]
fn a_new_key_replaces_the_old_one() {
    let system = System::default();
    let mut keys = defaults(&system);
    keys.set(Slot::Inbox, on("alt+space"), &mut system.register())
        .expect("changed");
    assert_eq!(
        system.registered(),
        [
            (Slot::Search, "⌃⌥P".to_owned()),
            (Slot::Inbox, "⌥Space".to_owned())
        ]
    );
}

#[test]
fn a_key_the_other_shortcut_uses_is_refused_both_ways() {
    let system = System::default();
    let mut keys = defaults(&system);
    assert_eq!(
        keys.set(Slot::Inbox, on("ctrl+alt+p"), &mut system.register()),
        Err("⌃⌥P already opens Search.".to_owned())
    );
    assert_eq!(
        keys.set(Slot::Search, on("ctrl+alt+i"), &mut system.register()),
        Err("⌃⌥I already opens the Inbox.".to_owned())
    );
    assert_eq!(keys.active(Slot::Inbox), Slot::Inbox.default_setting());
    assert_eq!(keys.active(Slot::Search), Slot::Search.default_setting());
    assert_eq!(system.registered().len(), 2);
}

#[test]
fn a_change_from_elsewhere_that_clashes_is_not_kept() {
    let system = System::default();
    let mut keys = defaults(&system);
    let kept = keys.changed(Slot::Inbox, &json!("ctrl+alt+p"), &mut system.register());
    assert_eq!(kept, Some(Slot::Inbox.default_setting()), "written back");
    assert_eq!(
        keys.failure(Slot::Inbox).as_deref(),
        Some("⌃⌥P already opens Search. ⌃⌥I stays.")
    );
    assert_eq!(keys.failure(Slot::Search), None);
}

#[test]
fn a_change_the_system_refuses_is_not_kept() {
    let system = System {
        refused: vec!["⌥Space"],
        ..System::default()
    };
    let mut keys = defaults(&system);
    let kept = keys.changed(Slot::Inbox, &json!("alt+space"), &mut system.register());
    assert_eq!(kept, Some(Slot::Inbox.default_setting()));
    assert_eq!(
        keys.failure(Slot::Inbox).as_deref(),
        Some("⌥Space is already used. ⌃⌥I stays.")
    );
    assert_eq!(system.registered().len(), 2, "the old key is still held");
    let kept = keys.changed(Slot::Inbox, &json!("alt+k"), &mut system.register());
    assert_eq!(kept, None);
    assert_eq!(keys.failure(Slot::Inbox), None);
    assert_eq!(keys.active(Slot::Inbox), on("alt+k"));
}

#[test]
fn a_key_without_control_option_or_command_is_never_registered() {
    let system = System::default();
    let keys = started(&system, Slot::Search.default_setting(), on("i"));
    assert_eq!(system.registered(), [(Slot::Search, "⌃⌥P".to_owned())]);
    assert!(keys.failure(Slot::Inbox).is_some());
}

#[test]
fn a_search_key_chosen_before_the_inbox_had_one_keeps_it() {
    let system = System::default();
    let keys = started(&system, on("ctrl+alt+i"), Slot::Inbox.default_setting());
    assert_eq!(system.registered(), [(Slot::Search, "⌃⌥I".to_owned())]);
    assert_eq!(keys.active(Slot::Inbox), Setting::Off);
    assert_eq!(
        keys.failure(Slot::Inbox).as_deref(),
        Some("⌃⌥I already opens Search.")
    );
}

#[test]
fn a_key_refused_at_start_stays_saved_until_the_user_turns_it_off() {
    let system = System {
        refused: vec!["⌃⌥I"],
        ..System::default()
    };
    let mut keys = defaults(&system);
    assert_eq!(keys.active(Slot::Inbox), Setting::Off);
    let same = keys.changed(Slot::Inbox, &json!("ctrl+alt+i"), &mut system.register());
    assert_eq!(
        same, None,
        "nothing to write back over the user's own choice"
    );
    let other = keys.changed(Slot::Inbox, &json!("alt+cmd+p"), &mut system.register());
    assert_eq!(other, None);
    assert_eq!(keys.failure(Slot::Inbox), None);
    let mut keys = defaults(&system);
    keys.changed(Slot::Inbox, &json!("off"), &mut system.register());
    assert_eq!(keys.failure(Slot::Inbox), None);
}

#[test]
fn the_shortcut_closes_the_inbox_only_when_it_is_open_and_in_front() {
    assert_eq!(inbox_press(true, true), InboxPress::Close);
    assert_eq!(inbox_press(true, false), InboxPress::Show);
    assert_eq!(inbox_press(false, true), InboxPress::Show);
    assert_eq!(inbox_press(false, false), InboxPress::Show);
}
