use notchling_locale as t;

#[test]
fn the_words_the_page_shows_come_from_messages_and_keep_their_english() {
    assert_eq!(t::settings::page_delivery(), "Delivery");
    assert_eq!(t::settings::delivery_adopt(), "Adopt Delivery");
    assert_eq!(t::settings::delivery_save(), "Propose Change");
    assert_eq!(
        t::settings::delivery_opened("214"),
        "Pull request #214 is open."
    );
    assert_eq!(
        t::settings::delivery_change_line("size.t1Lines", "400", "250"),
        "size.t1Lines: 400 → 250"
    );
    assert_eq!(
        t::settings::delivery_merged(1, 30),
        "1 change merged in 30 days"
    );
    assert_eq!(
        t::settings::delivery_merged(42, 30),
        "42 changes merged in 30 days"
    );
    assert_eq!(
        t::settings::delivery_main_red(1),
        "The default branch went red 1 time"
    );
}

#[test]
fn titles_and_buttons_are_in_title_case() {
    for title in [
        t::settings::page_delivery(),
        t::settings::delivery_adopt(),
        t::settings::delivery_tiers(),
        t::settings::delivery_size(),
        t::settings::delivery_train(),
        t::settings::delivery_runners(),
        t::settings::delivery_changes(),
        t::settings::delivery_status(),
        t::settings::delivery_save(),
        t::settings::delivery_discard(),
        t::settings::delivery_measure(),
        t::settings::delivery_train_turn_on(),
        t::settings::delivery_train_turn_off(),
        t::settings::delivery_runner_own(),
    ] {
        for word in title.split(' ') {
            assert!(
                word.chars().next().is_some_and(char::is_uppercase),
                "{title}"
            );
        }
    }
}
