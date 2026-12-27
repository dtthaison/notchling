use serde_json::json;

use super::*;
use crate::testutil::Scratch;

const DEFAULT: Setting = Slot::Search.default_setting();
const KEY: &str = Slot::Search.key();

fn mods(ctrl: bool, alt: bool, shift: bool, cmd: bool) -> Mods {
    Mods {
        ctrl,
        alt,
        shift,
        cmd,
    }
}

fn label_of(text: &str) -> Option<String> {
    Shortcut::parse(text).map(|s| s.label())
}

#[test]
fn the_default_is_control_option_p() {
    assert_eq!(SEARCH_DEFAULT.value(), "ctrl+alt+p");
    assert_eq!(SEARCH_DEFAULT.label(), "⌃⌥P");
    assert_eq!(SEARCH_DEFAULT.carbon(), Some((0x23, 0x1800)));
    assert_eq!(Setting::parse("ctrl+alt+p"), Some(DEFAULT));
}

#[test]
fn values_round_trip_in_one_order() {
    for text in [
        "ctrl+alt+p",
        "shift+cmd+k",
        "alt+space",
        "ctrl+alt+shift+cmd+7",
    ] {
        assert_eq!(
            Shortcut::parse(text).map(|s| s.value()).as_deref(),
            Some(text)
        );
    }
    let loose = Shortcut::parse(" Command + Option + P ").map(|s| s.value());
    assert_eq!(loose.as_deref(), Some("alt+cmd+p"));
}

#[test]
fn what_cannot_be_registered_does_not_parse() {
    for text in [
        "",
        "ctrl+alt",
        "ctrl+alt+pp",
        "hyper+p",
        "ctrl+alt+f5",
        "ctrl+alt+é",
        "+",
    ] {
        assert_eq!(Shortcut::parse(text), None, "{text:?}");
    }
    assert_eq!(Setting::parse("nonsense"), None);
}

#[test]
fn labels_use_the_mac_order() {
    assert_eq!(
        label_of("cmd+shift+alt+ctrl+space").as_deref(),
        Some("⌃⌥⇧⌘Space")
    );
    assert_eq!(Setting::Off.label(), "Off");
    assert_eq!(DEFAULT.label(), "⌃⌥P");
}

#[test]
fn carbon_codes_and_modifier_bits() {
    let key = |text: &str| Shortcut::parse(text).and_then(|s| s.carbon());
    assert_eq!(key("cmd+shift+p"), Some((0x23, 0x300)));
    assert_eq!(key("ctrl+space"), Some((0x31, 0x1000)));
    assert_eq!(key("alt+a"), Some((0x00, 0x800)));
    assert_eq!(key("ctrl+alt+shift+cmd+0"), Some((0x1D, 0x1B00)));
    let codes: Vec<u32> = CODES.iter().map(|(_, c)| *c).collect();
    let mut unique = codes.clone();
    unique.sort_unstable();
    unique.dedup();
    assert_eq!(unique.len(), codes.len(), "one code per key");
}

#[test]
fn a_keystroke_names_a_shortcut() {
    let m = mods(true, true, false, false);
    let want = Shortcut::parse("ctrl+alt+p");
    assert_eq!(Shortcut::from_keystroke("p", m), want);
    assert_eq!(Shortcut::from_keystroke("P", m), want);
    assert_eq!(
        Shortcut::from_keystroke("space", m),
        Shortcut::parse("ctrl+alt+space")
    );
    assert_eq!(Shortcut::from_keystroke("f5", m), None);
    assert_eq!(Shortcut::from_keystroke("escape", m), None);
}

#[test]
fn a_shortcut_needs_control_option_or_command() {
    let bad = |text: &str| Shortcut::parse(text).and_then(|s| s.problem());
    assert!(bad("p").is_some());
    assert!(bad("shift+p").is_some());
    for ok in ["ctrl+p", "alt+p", "cmd+p", "ctrl+alt+p", "shift+cmd+p"] {
        assert_eq!(bad(ok), None, "{ok}");
    }
}

#[test]
fn command_with_a_letter_warns_but_is_allowed() {
    let clash = |text: &str| Shortcut::parse(text).and_then(|s| s.clash());
    assert!(clash("cmd+p").is_some());
    assert!(clash("shift+cmd+p").is_some());
    assert_eq!(clash("alt+cmd+p"), None);
    assert_eq!(clash("cmd+space"), None);
    assert_eq!(clash("cmd+1"), None);
    assert_eq!(clash("ctrl+alt+p"), None);
    assert_eq!(Shortcut::parse("cmd+p").and_then(|s| s.problem()), None);
}

#[test]
fn the_setting_is_a_shortcut_or_off() {
    let read = |value| Slot::Search.setting(Some(&value));
    assert_eq!(Setting::parse(OFF), Some(Setting::Off));
    assert_eq!(Setting::parse("Off"), Some(Setting::Off));
    assert_eq!(Setting::Off.value(), "off");
    assert_eq!(read(json!("off")), Setting::Off);
    assert_eq!(read(json!("alt+space")).label(), "⌥Space");
    assert_eq!(read(json!("garbage")), DEFAULT);
    assert_eq!(read(json!(3)), DEFAULT);
}

#[test]
fn each_key_is_listed_with_its_default() {
    for (slot, default) in [(Slot::Search, SEARCH_DEFAULT), (Slot::Inbox, INBOX_DEFAULT)] {
        let spec = notchling_engine::settings::spec(slot.key()).expect("the key is listed");
        assert_eq!(
            spec.default_value().as_ref().and_then(|v| v.as_str()),
            Some(default.value().as_str())
        );
    }
}

#[test]
fn the_setting_is_read_from_the_store_and_defaults_without_one() {
    let s = Scratch::new("shortcut");
    let search = |path| read(path, Slot::Search);
    assert_eq!(search(s.path()), DEFAULT, "no file");
    let mut store = Settings::open(&s.path().join("settings.json")).expect("open settings");
    assert_eq!(Slot::Search.read(&store), DEFAULT, "no value");
    store.set(KEY, json!("off")).expect("set");
    assert_eq!(search(s.path()), Setting::Off);
    assert_eq!(
        read(s.path(), Slot::Inbox),
        Slot::Inbox.default_setting(),
        "the other key is its own"
    );
    store.set(KEY, json!("cmd+alt+k")).expect("set");
    assert_eq!(search(s.path()).label(), "⌥⌘K");
    store.set(KEY, json!("???")).expect("set");
    assert_eq!(search(s.path()), DEFAULT, "an unreadable value");
}

#[test]
fn the_bell_tip_names_the_shortcut_while_there_is_one() {
    assert_eq!(
        bell_tip(Slot::Inbox.default_setting()),
        "Notifications that need you (⌃⌥I)"
    );
    assert_eq!(bell_tip(Setting::Off), "Notifications that need you");
}

#[test]
fn inside_notchling_the_key_stays_command_shift_p() {
    assert_eq!(IN_WINDOW_KEY, "cmd-shift-p");
    assert_eq!(IN_WINDOW_LABEL, "⌘⇧P");
    assert_eq!(label_of("cmd+shift+p").as_deref(), Some("⇧⌘P"));
}

#[test]
fn a_change_made_elsewhere_applies_only_for_this_key_and_only_when_it_differs() {
    let changed = |key: &str, value, active| changed_to(Slot::Search, key, &value, active);
    assert_eq!(changed("chatHistory", json!("off"), DEFAULT), None);
    assert_eq!(
        changed(Slot::Inbox.key(), json!("off"), DEFAULT),
        None,
        "the other shortcut's key"
    );
    assert_eq!(
        changed(KEY, json!("ctrl+alt+p"), DEFAULT),
        None,
        "already active"
    );
    assert_eq!(
        changed(KEY, json!("alt+space"), DEFAULT).map(|s| s.label()),
        Some("⌥Space".to_owned())
    );
    assert_eq!(changed(KEY, json!("off"), DEFAULT), Some(Setting::Off));
    assert_eq!(changed(KEY, json!("off"), Setting::Off), None);
    assert_eq!(
        changed(KEY, json!("ctrl+alt+p"), Setting::Off),
        Some(DEFAULT),
        "a key that failed at start is tried again"
    );
    assert_eq!(
        changed(KEY, json!("garbage"), Setting::Off),
        Some(DEFAULT),
        "an unreadable value means what the next start would use"
    );
}

#[test]
fn a_refusal_says_which_key_stays() {
    assert_eq!(
        refusal("Another app holds it.", DEFAULT),
        "Another app holds it. ⌃⌥P stays."
    );
    assert_eq!(
        refusal("Another app holds it.", Setting::Off),
        "Another app holds it."
    );
}
