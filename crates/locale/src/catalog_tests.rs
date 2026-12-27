use crate::catalog::{catalog, id_of, Body, Catalog, Module, Source, Table, Text, CATALOG};
use crate::choose::Choice;
use crate::state::Active;

const SHARE_AN_ID: [&str; 2] = ["chat-w479599", "chat-w662382"];
const SHARE_A_SLOT: [&str; 4] = ["test-a", "test-i", "test-q", "test-y"];

static CROWDED: Catalog = catalog!(Source {
    languages: &["en", "pt"],
    modules: &[
        Module {
            words: &[
                (SHARE_A_SLOT[0], Body::Plain("a")),
                (SHARE_A_SLOT[1], Body::Plain("i")),
            ],
            translated: &[&[(SHARE_A_SLOT[1], Body::Plain("i-pt"))]],
        },
        Module {
            words: &[(SHARE_A_SLOT[2], Body::Plain("q"))],
            translated: &[&[(SHARE_A_SLOT[2], Body::Plain("q-pt"))]],
        },
    ],
});

fn active(tag: &'static str, pseudo: bool) -> Active {
    let choice = Choice {
        tag,
        pseudo,
        region: None,
        mark_fallback: false,
    };
    Active::with_catalog(&choice, CROWDED)
}

fn text(key: &str) -> Text {
    Text(id_of(key))
}

#[test]
fn an_id_is_the_fnv_hash_of_the_key() {
    assert_eq!(id_of(""), 0x811c_9dc5);
    assert_eq!(id_of("a"), 0xe40c_292c);
    assert_eq!(id_of("foobar"), 0xbf9c_f968);
    assert_eq!(crate::units::LIST_SEPARATOR, text("units-list-separator"));
}

#[test]
fn every_word_is_found_by_its_key_and_its_id() {
    assert!(CATALOG.keys.len() > 1000);
    for (at, key) in CATALOG.keys.iter().enumerate() {
        assert_eq!(CATALOG.position(text(key)), Some(at), "{key}");
        assert_eq!(CATALOG.find(key), Some(text(key)), "{key}");
        assert!(CATALOG.body(0, at).is_some(), "{key}");
    }
}

#[test]
fn words_that_share_a_slot_keep_their_own_text() {
    let slots = SHARE_A_SLOT.map(|key| id_of(key) & 7);
    assert_eq!(slots, [slots[0]; 4]);
    let [a, i, q, missing] = SHARE_A_SLOT;
    let english = active("en", false);
    assert_eq!([a, i, q].map(|key| english.get(text(key))), ["a", "i", "q"]);
    assert_eq!(english.get(text(missing)), "");
    assert_eq!(CROWDED.position(text(missing)), None);
    assert_eq!(CROWDED.find(missing), None);
}

#[test]
fn each_language_answers_or_falls_back() {
    let [a, i, q, _] = SHARE_A_SLOT;
    let portuguese = active("pt", false);
    assert_eq!(
        [a, i, q].map(|key| portuguese.get(text(key))),
        ["a", "i-pt", "q-pt"]
    );
}

#[test]
fn the_pseudo_language_changes_every_word() {
    let [a, i, q, missing] = SHARE_A_SLOT;
    let pseudo = active("en", true);
    for (key, english) in [(a, "a"), (i, "i"), (q, "q")] {
        assert_eq!(pseudo.get(text(key)), crate::pseudo::transform(english));
    }
    assert_eq!(pseudo.get(text(missing)), "");
}

#[test]
fn a_key_with_the_id_of_another_word_is_not_that_word() {
    let [first, second] = SHARE_AN_ID;
    assert_eq!(id_of(first), id_of(second));
    static ONE: Catalog = catalog!(Source {
        languages: &["en"],
        modules: &[Module {
            words: &[(SHARE_AN_ID[0], Body::Plain("first"))],
            translated: &[],
        }],
    });
    assert_eq!(ONE.find(first), Some(text(first)));
    assert_eq!(ONE.find(second), None);
}

#[test]
#[should_panic(expected = "two words share an id")]
fn a_catalog_with_two_words_of_one_id_is_refused() {
    let _ = Table::<2, 8, 2>::build(Source {
        languages: &["en"],
        modules: &[Module {
            words: &[
                (SHARE_AN_ID[0], Body::Plain("first")),
                (SHARE_AN_ID[1], Body::Plain("second")),
            ],
            translated: &[],
        }],
    });
}

#[test]
#[should_panic(expected = "a translated word is missing in English")]
fn a_translation_without_its_english_word_is_refused() {
    let _ = Table::<1, 4, 2>::build(Source {
        languages: &["en", "pt"],
        modules: &[Module {
            words: &[(SHARE_A_SLOT[0], Body::Plain("a"))],
            translated: &[&[(SHARE_A_SLOT[1], Body::Plain("i-pt"))]],
        }],
    });
}
