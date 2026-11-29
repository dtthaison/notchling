use notchling_locale as t;

use super::model::{level_word, outcome_word};

#[test]
fn outcomes_and_levels_read_from_messages() {
    assert_eq!(outcome_word(Some("pass")), t::bots::board_outcome_pass());
    assert_eq!(outcome_word(Some("issues")), "Found issues");
    assert_eq!(outcome_word(None), "Running");
    assert_eq!(outcome_word(Some("failed")), "Failed");
    assert_eq!(outcome_word(Some("odd")), "Interrupted");
    assert_eq!(level_word("review_only"), "Review only");
    assert_eq!(level_word("active"), "Active");
    assert_eq!(level_word("other"), "other");
}

#[test]
fn the_board_words_are_short_and_plain() {
    assert_eq!(t::bots::board_stop_all(), "Stop All");
    assert_eq!(t::bots::board_title(), "Bots");
    assert_eq!(t::bots::board_quiet(1), "1 quiet project");
    assert_eq!(t::bots::board_quiet(3), "3 quiet projects");
    assert_eq!(t::bots::board_waiting(1), "1 item waits for you");
    assert_eq!(t::bots::board_waiting(2), "2 items wait for you");
    assert!(t::bots::board_empty().starts_with("No bots are installed."));
}
