use super::{full_text, has_pastes, parts, Part};

fn bodies(list: &[&str]) -> Vec<String> {
    list.iter().map(|s| s.to_string()).collect()
}

#[test]
fn a_message_with_no_pastes_is_one_run_of_words() {
    assert_eq!(parts("hello", &[]), [Part::Words("hello")]);
    assert_eq!(full_text("hello", &[]), "hello");
    assert!(!has_pastes("hello", &[]));
}

#[test]
fn each_placeholder_takes_its_body_in_order() {
    let text = "see [Pasted text +2 lines] and [Pasted text] ok";
    let pastes = bodies(&["a\nb", "one"]);
    assert_eq!(
        parts(text, &pastes),
        [
            Part::Words("see"),
            Part::Paste {
                index: 0,
                label: "[Pasted text +2 lines]"
            },
            Part::Words("and"),
            Part::Paste {
                index: 1,
                label: "[Pasted text]"
            },
            Part::Words("ok"),
        ]
    );
    assert_eq!(full_text(text, &pastes), "see a\nb and one ok");
    assert!(has_pastes(text, &pastes));
}

#[test]
fn a_placeholder_with_no_body_stays_as_typed() {
    let text = "[Pasted text +2 lines] then [Pasted text]";
    let pastes = bodies(&["a\nb"]);
    assert_eq!(full_text(text, &pastes), "a\nb then [Pasted text]");
    assert_eq!(
        parts(text, &pastes),
        [
            Part::Paste {
                index: 0,
                label: "[Pasted text +2 lines]"
            },
            Part::Words("then [Pasted text]"),
        ]
    );
}

#[test]
fn text_that_only_looks_like_a_placeholder_is_left_alone() {
    let pastes = bodies(&["x"]);
    assert_eq!(
        full_text("[Pasted text +x lines]", &pastes),
        "[Pasted text +x lines]"
    );
    assert_eq!(full_text("[Pasted textual]", &pastes), "[Pasted textual]");
    assert!(!has_pastes("[Pasted text +2 line]", &pastes));
}

#[test]
fn a_message_with_bodies_but_no_placeholder_shows_as_it_is() {
    let pastes = bodies(&["x"]);
    assert_eq!(parts("plain", &pastes), [Part::Words("plain")]);
    assert_eq!(full_text("plain", &pastes), "plain");
}

#[test]
fn a_placeholder_the_person_typed_does_not_take_a_body() {
    let text = "Explain [Pasted text] in [Pasted text +2 lines]";
    let pastes = bodies(&["first\nsecond"]);
    assert_eq!(
        full_text(text, &pastes),
        "Explain [Pasted text] in first\nsecond"
    );
    assert_eq!(
        parts(text, &pastes),
        [
            Part::Words("Explain [Pasted text] in"),
            Part::Paste {
                index: 0,
                label: "[Pasted text +2 lines]"
            },
        ]
    );
}
