use super::*;
use crate::settings::KEYS;

#[test]
fn every_key_has_one_page_or_is_never_shown() {
    for key in KEYS {
        let pages = PAGES
            .iter()
            .filter(|(_, keys)| keys.contains(&key.name))
            .count();
        let unshown = UNSHOWN.contains(&key.name);
        assert_eq!(
            pages + usize::from(unshown),
            1,
            "{} needs exactly one Settings page or a place in UNSHOWN",
            key.name
        );
    }
    for name in PAGES
        .iter()
        .flat_map(|(_, keys)| keys.iter())
        .chain(UNSHOWN)
    {
        assert!(KEYS.iter().any(|k| k.name == *name), "{name} is not a key");
    }
}

#[test]
fn keys_without_a_row_still_have_a_page() {
    assert_eq!(page_of("semanticPaused"), Some("search"));
    assert_eq!(page_of("costPreset"), Some("costs"));
    assert_eq!(page_of("clusterFailover"), Some("permissions"));
    assert_eq!(page_of("limitSwitchAt"), Some("limits"));
    assert_eq!(page_of("chatWindowFrame"), None);
}
