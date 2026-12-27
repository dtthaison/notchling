use serde_json::json;

use super::*;
use crate::settings::spec;

#[test]
fn each_slot_has_its_own_key_and_default() {
    assert_eq!(Slot::Search.key(), "searchShortcut");
    assert_eq!(Slot::Inbox.key(), "inboxShortcut");
    assert_eq!(Slot::Inbox.default_setting().label(), "⌃⌥I");
    assert_eq!(Slot::Search.default_setting().label(), "⌃⌥P");
    assert_eq!(INBOX_DEFAULT.carbon(), Some((0x22, 0x1800)));
    for slot in Slot::ALL {
        assert_eq!(Slot::of(slot.key()), Some(slot));
        assert_eq!(slot.other().other(), slot);
        assert_ne!(slot.other(), slot);
        let listed = spec(slot.key()).expect("the key is listed");
        let stored = listed.default_value().expect("a default");
        assert_eq!(slot.setting(Some(&stored)), slot.default_setting());
    }
    assert_eq!(Slot::of("showPet"), None);
}

#[test]
fn an_unreadable_or_missing_value_is_the_slots_own_default() {
    for value in [None, Some(json!("garbage")), Some(json!(3))] {
        assert_eq!(
            Slot::Inbox.setting(value.as_ref()),
            Slot::Inbox.default_setting()
        );
    }
    assert_eq!(Slot::Inbox.setting(Some(&json!("off"))), Setting::Off);
}

#[test]
fn only_a_key_that_is_on_can_be_taken() {
    let p = Slot::Search.default_setting();
    let loose = Setting::parse("Option + Control + P").expect("a shortcut");
    assert!(loose.taken_by(p), "the same keys, written another way");
    assert!(!Slot::Inbox.default_setting().taken_by(p));
    assert!(!Setting::Off.taken_by(Setting::Off));
}
