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
    let kept = keys.changed(
        Slot::Inbox,
        &json!("ctrl+alt+p"),
        None,
        &mut system.register(),
    );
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
    let kept = keys.changed(
        Slot::Inbox,
        &json!("alt+space"),
        None,
        &mut system.register(),
    );
    assert_eq!(kept, Some(Slot::Inbox.default_setting()));
    assert_eq!(
        keys.failure(Slot::Inbox).as_deref(),
        Some("⌥Space is already used. ⌃⌥I stays.")
    );
    assert_eq!(system.registered().len(), 2, "the old key is still held");
    let kept = keys.changed(Slot::Inbox, &json!("alt+k"), None, &mut system.register());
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
    let same = keys.changed(
        Slot::Inbox,
        &json!("ctrl+alt+i"),
        None,
        &mut system.register(),
    );
    assert_eq!(
        same, None,
        "nothing to write back over the user's own choice"
    );
    let other = keys.changed(
        Slot::Inbox,
        &json!("alt+cmd+p"),
        None,
        &mut system.register(),
    );
    assert_eq!(other, None);
    assert_eq!(keys.failure(Slot::Inbox), None);
    let mut keys = defaults(&system);
    keys.changed(Slot::Inbox, &json!("off"), None, &mut system.register());
    assert_eq!(keys.failure(Slot::Inbox), None);
}

#[test]
fn the_shortcut_closes_the_inbox_only_when_it_is_open_and_in_front() {
    assert_eq!(inbox_press(true, true), InboxPress::Close);
    assert_eq!(inbox_press(true, false), InboxPress::Show);
    assert_eq!(inbox_press(false, true), InboxPress::Show);
    assert_eq!(inbox_press(false, false), InboxPress::Show);
}

#[test]
fn a_key_the_other_shortcut_frees_is_taken_at_once() {
    let system = System::default();
    let mut keys = started(&system, on("ctrl+alt+i"), Slot::Inbox.default_setting());
    keys.set(Slot::Search, on("ctrl+alt+k"), &mut system.register())
        .expect("moved");
    assert_eq!(keys.active(Slot::Inbox), Slot::Inbox.default_setting());
    assert_eq!(keys.failure(Slot::Inbox), None);
    assert_eq!(
        system.registered(),
        [
            (Slot::Search, "⌃⌥K".to_owned()),
            (Slot::Inbox, "⌃⌥I".to_owned())
        ]
    );
}

#[test]
fn turning_the_holder_off_hands_its_key_to_the_waiting_shortcut() {
    let system = System::default();
    let mut keys = started(&system, on("ctrl+alt+i"), Slot::Inbox.default_setting());
    keys.set(Slot::Search, Setting::Off, &mut system.register())
        .expect("removed");
    assert_eq!(system.registered(), [(Slot::Inbox, "⌃⌥I".to_owned())]);
    assert_eq!(keys.failure(Slot::Inbox), None);
    assert_eq!(
        keys.set(Slot::Search, on("ctrl+alt+i"), &mut system.register()),
        Err("⌃⌥I already opens the Inbox.".to_owned())
    );
}

#[test]
fn a_change_from_elsewhere_that_frees_a_key_hands_it_over() {
    let system = System::default();
    let mut keys = started(&system, on("ctrl+alt+i"), Slot::Inbox.default_setting());
    let kept = keys.changed(
        Slot::Search,
        &json!("ctrl+alt+k"),
        Some(Slot::Inbox.default_setting()),
        &mut system.register(),
    );
    assert_eq!(kept, None);
    assert_eq!(keys.active(Slot::Inbox), Slot::Inbox.default_setting());
    assert_eq!(keys.failure(Slot::Inbox), None);
}

fn caught_up(system: &System, keys: &mut HotKeys, slot: Slot, stored: &mut [Setting; 2]) {
    let own = usize::from(slot == Slot::Inbox);
    let value = json!(stored[own].value());
    let other = Some(stored[1 - own]);
    let kept = keys.changed(slot, &value, other, &mut system.register());
    stored[own] = kept.unwrap_or(stored[own]);
}

#[test]
fn moves_made_while_disconnected_apply_in_either_order() {
    let inbox_stays = Some("⌥Space is already used. ⌃⌥I stays.");
    let search_stays = Some("⌥Space is already used. ⌃⌥P stays.");
    let cases = [
        (
            ["ctrl+alt+i", "ctrl+alt+k"],
            ["ctrl+alt+i", "ctrl+alt+k"],
            [None, None],
        ),
        (
            ["ctrl+alt+i", "ctrl+alt+p"],
            ["ctrl+alt+i", "ctrl+alt+p"],
            [None, None],
        ),
        (
            ["ctrl+alt+k", "alt+space"],
            ["ctrl+alt+k", "ctrl+alt+i"],
            [None, inbox_stays],
        ),
        (
            ["ctrl+alt+p", "alt+space"],
            ["ctrl+alt+p", "ctrl+alt+i"],
            [None, inbox_stays],
        ),
        (
            ["alt+space", "ctrl+alt+k"],
            ["ctrl+alt+p", "ctrl+alt+k"],
            [search_stays, None],
        ),
    ];
    for order in [[Slot::Search, Slot::Inbox], [Slot::Inbox, Slot::Search]] {
        for (wanted, ends, said) in cases {
            let system = System {
                refused: vec!["⌥Space"],
                ..System::default()
            };
            let mut keys = defaults(&system);
            let mut stored = wanted.map(on);
            for slot in order {
                caught_up(&system, &mut keys, slot, &mut stored);
            }
            let [search, inbox] = ends.map(on);
            let case = format!("{order:?} {wanted:?}");
            assert_eq!(stored, [search, inbox], "{case}: what the settings keep");
            assert_eq!(keys.active(Slot::Search), search, "{case}");
            assert_eq!(keys.active(Slot::Inbox), inbox, "{case}");
            assert_eq!(keys.failure(Slot::Search).as_deref(), said[0], "{case}");
            assert_eq!(keys.failure(Slot::Inbox).as_deref(), said[1], "{case}");
            assert_eq!(system.registered().len(), 2, "{case}");
        }
    }
}

#[test]
fn a_key_the_store_gives_both_shortcuts_is_still_refused() {
    let system = System::default();
    let mut keys = defaults(&system);
    let kept = keys.changed(
        Slot::Inbox,
        &json!("ctrl+alt+p"),
        Some(Slot::Search.default_setting()),
        &mut system.register(),
    );
    assert_eq!(kept, Some(Slot::Inbox.default_setting()));
    assert_eq!(keys.active(Slot::Search), Slot::Search.default_setting());
    assert_eq!(system.registered().len(), 2);
}

#[test]
fn the_old_key_is_written_back_only_over_the_value_that_was_refused() {
    let dir = crate::testutil::Scratch::new("shortcut-keep");
    let mut store = Settings::open(&dir.path().join("settings.json")).expect("a store");
    let old = Slot::Inbox.default_setting();
    let refused = json!("alt+space");
    store
        .set("inboxShortcut", json!("ctrl+alt+k"))
        .expect("set");
    assert_eq!(keep(&mut store, Slot::Inbox, &refused, old), None);
    assert_eq!(store.get("inboxShortcut"), Some(json!("ctrl+alt+k")));
    store.set("inboxShortcut", refused.clone()).expect("set");
    let written = keep(&mut store, Slot::Inbox, &refused, old);
    assert_eq!(written, Some(json!("ctrl+alt+i")));
    assert_eq!(store.get("inboxShortcut"), Some(json!("ctrl+alt+i")));
    store
        .set("searchShortcut", json!("ctrl+alt+i"))
        .expect("set");
    store.set("inboxShortcut", refused.clone()).expect("set");
    assert_eq!(keep(&mut store, Slot::Inbox, &refused, old), None);
}
