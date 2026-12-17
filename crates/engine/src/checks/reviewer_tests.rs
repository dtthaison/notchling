use super::files::MemFiles;
use super::model::{ItemCard, ItemState, Scorecard};
use super::reviewer::{level_word, overlay, Inputs, Reviewer, REVIEW_ITEM};
use super::*;
use crate::bots::model::Level;
use notchling_locale as t;

const CRATE: (&str, &str) = ("Cargo.toml", "[package]\nname = \"demo\"\n");

fn card_with(files: &[(&str, &str)], reviewer: Reviewer) -> Scorecard {
    scan_with(
        "demo",
        &MemFiles::new(files),
        &NoSpawn,
        &Inputs::with(reviewer),
    )
}

fn card(files: &[(&str, &str)], bot: Option<Level>) -> Scorecard {
    card_with(files, bot.map_or(Reviewer::None, Reviewer::On))
}

fn judgment(card: &Scorecard) -> model::LayerState {
    card.layers
        .iter()
        .find(|l| l.id == model::Layer::Judgment)
        .map(|l| l.state)
        .unwrap_or_else(|| panic!("no judgment layer"))
}

fn item(card: &Scorecard, id: &str) -> ItemCard {
    card.layers
        .iter()
        .flat_map(|l| l.items.iter())
        .find(|i| i.item == id)
        .cloned()
        .unwrap_or_else(|| panic!("no {id} item"))
}

fn files_of(review: &ItemCard) -> Vec<String> {
    review.evidence.iter().map(|e| e.file.clone()).collect()
}

fn codeowners(files: &[String]) -> bool {
    files.iter().any(|f| f.ends_with("CODEOWNERS"))
}

#[test]
fn the_reviewer_bot_on_meets_the_review_item_and_names_itself() {
    for level in [Level::Active, Level::ReviewOnly] {
        let review = item(&card(&[CRATE], Some(level)), REVIEW_ITEM);
        assert_eq!(review.state, ItemState::Present, "{level:?}");
        assert_eq!(review.evidence.len(), 1, "{level:?}");
        let first = review.evidence[0].clone();
        assert_eq!(first.file, t::settings::checks_review_bot());
        assert_eq!(first.file, "Notchling Reviewer");
        assert_eq!(first.line, None);
        assert_eq!(first.text.as_deref(), Some(level_word(level)));
    }
}

#[test]
fn the_reviewer_bot_off_and_no_codeowners_leaves_the_review_item_missing() {
    for bot in [None, Some(Level::Off)] {
        let review = item(&card(&[CRATE], bot), REVIEW_ITEM);
        assert_eq!(review.state, ItemState::Missing, "{bot:?}");
        assert!(review.evidence.is_empty(), "{bot:?}");
    }
}

#[test]
fn codeowners_still_meets_the_review_item_without_the_bot() {
    let owners = (".github/CODEOWNERS", "* @team\n");
    let review = item(&card(&[CRATE, owners], None), REVIEW_ITEM);
    assert_eq!(review.state, ItemState::Present);
    let files = files_of(&review);
    assert!(codeowners(&files), "{files:?}");
    assert!(!files.contains(&t::settings::checks_review_bot().to_string()));
}

#[test]
fn the_bot_comes_first_and_codeowners_stays_listed_when_both_are_there() {
    let owners = ("CODEOWNERS", "* @team\n");
    let review = item(
        &card(&[CRATE, owners], Some(Level::ReviewOnly)),
        REVIEW_ITEM,
    );
    assert_eq!(review.state, ItemState::Present);
    let files = files_of(&review);
    assert_eq!(files[0], t::settings::checks_review_bot());
    assert!(codeowners(&files[1..]), "{files:?}");
    assert!(files.len() <= MAX_EVIDENCE);
}

#[test]
fn the_reviewer_bot_changes_no_other_item_and_scan_has_no_bot() {
    let files = [CRATE];
    let plain = scan("demo", &MemFiles::new(&files), &NoSpawn);
    assert_eq!(plain, card(&files, None));
    let with_bot = card(&files, Some(Level::Active));
    for (a, b) in plain.layers.iter().zip(with_bot.layers.iter()) {
        for (x, y) in a.items.iter().zip(b.items.iter()) {
            if x.item != REVIEW_ITEM {
                assert_eq!(x, y);
            }
        }
    }
}

#[test]
fn a_reviewer_set_while_bots_are_off_does_not_count_and_says_so() {
    let review = item(
        &card_with(&[CRATE], Reviewer::BotsOff(Level::ReviewOnly)),
        REVIEW_ITEM,
    );
    assert_eq!(review.state, ItemState::Missing);
    assert_eq!(review.evidence.len(), 1);
    assert_eq!(review.evidence[0].file, t::settings::checks_review_bot());
    assert_eq!(
        review.evidence[0].text,
        Some(t::settings::checks_review_bot_bots_off(level_word(
            Level::ReviewOnly
        )))
    );
    let owners = ("CODEOWNERS", "* @team\n");
    let with_owners = card_with(&[CRATE, owners], Reviewer::BotsOff(Level::Active));
    let review = item(&with_owners, REVIEW_ITEM);
    assert_eq!(review.state, ItemState::Present);
    assert!(!files_of(&review).contains(&t::settings::checks_review_bot().to_string()));
}

#[test]
fn an_unknown_reviewer_says_it_is_not_known_instead_of_missing_silently() {
    let review = item(&card_with(&[CRATE], Reviewer::Unknown), REVIEW_ITEM);
    assert_eq!(review.state, ItemState::Missing);
    assert_eq!(review.evidence.len(), 1);
    assert_eq!(review.evidence[0].file, t::settings::checks_review_bot());
    assert_eq!(
        review.evidence[0].text.as_deref(),
        Some(t::settings::checks_review_bot_unknown())
    );
}

#[test]
fn the_overlay_of_a_plain_card_matches_a_scan_for_every_reviewer_state() {
    let owners = ("CODEOWNERS", "* @team\n");
    for files in [vec![CRATE], vec![CRATE, owners]] {
        let plain = card_with(&files, Reviewer::None);
        for reviewer in [
            Reviewer::None,
            Reviewer::Unknown,
            Reviewer::BotsOff(Level::Watch),
            Reviewer::On(Level::Off),
            Reviewer::On(Level::Watch),
            Reviewer::On(Level::Active),
        ] {
            let inputs = Inputs::with(reviewer);
            assert_eq!(
                overlay(&plain, &inputs),
                card_with(&files, reviewer),
                "{reviewer:?}"
            );
        }
    }
}

#[test]
fn turning_the_reviewer_on_and_off_recomputes_the_layer_and_the_summary() {
    let plain = card(&[CRATE], None);
    assert_eq!(judgment(&plain), model::LayerState::None);
    let on = overlay(&plain, &Inputs::with(Reviewer::On(Level::ReviewOnly)));
    assert_eq!(judgment(&on), model::LayerState::Partial);
    assert_eq!(on.summary.partial, plain.summary.partial + 1);
    let off_again = overlay(&plain, &Inputs::with(Reviewer::None));
    assert_eq!(off_again, plain);
    let twice = overlay(&on, &Inputs::with(Reviewer::On(Level::Active)));
    let review = item(&twice, REVIEW_ITEM);
    assert_eq!(review.evidence.len(), 1);
    assert_eq!(
        review.evidence[0].text.as_deref(),
        Some(level_word(Level::Active))
    );
}

fn watch_note() -> String {
    t::settings::checks_review_bot_watch(level_word(Level::Watch))
}

#[test]
fn a_reviewer_that_only_watches_does_not_meet_the_review_item() {
    for reviewer in [
        Reviewer::On(Level::Watch),
        Reviewer::BotsOff(Level::Watch),
    ] {
        let review = item(&card_with(&[CRATE], reviewer), REVIEW_ITEM);
        assert_eq!(review.state, ItemState::Missing, "{reviewer:?}");
        assert_eq!(review.evidence.len(), 1, "{reviewer:?}");
        assert_eq!(review.evidence[0].file, t::settings::checks_review_bot());
        assert_eq!(review.evidence[0].text, Some(watch_note()));
        assert_eq!(watch_note(), "Watch, doesn't review pull requests");
    }
    let owners = ("CODEOWNERS", "* @team\n");
    let with_owners = card_with(&[CRATE, owners], Reviewer::On(Level::Watch));
    let review = item(&with_owners, REVIEW_ITEM);
    assert_eq!(review.state, ItemState::Present);
    assert!(!files_of(&review).contains(&t::settings::checks_review_bot().to_string()));
    let plain = card(&[CRATE], None);
    let watching = overlay(&plain, &Inputs::with(Reviewer::On(Level::Watch)));
    assert_eq!(judgment(&watching), judgment(&plain));
    assert_eq!(watching.summary, plain.summary);
}

#[test]
fn a_card_saved_with_the_reviewer_baked_in_goes_back_to_missing() {
    let baked = card(&[CRATE], Some(Level::ReviewOnly));
    assert_eq!(item(&baked, REVIEW_ITEM).state, ItemState::Present);
    for reviewer in [
        Reviewer::None,
        Reviewer::On(Level::Off),
        Reviewer::BotsOff(Level::Active),
        Reviewer::On(Level::Watch),
        Reviewer::Unknown,
    ] {
        let shown = overlay(&baked, &Inputs::with(reviewer));
        let review = item(&shown, REVIEW_ITEM);
        assert_eq!(review.state, ItemState::Missing, "{reviewer:?}");
        assert_eq!(judgment(&shown), model::LayerState::None, "{reviewer:?}");
        assert!(files_of(&review)
            .iter()
            .all(|f| f == t::settings::checks_review_bot()));
        let plain = card_with(&[CRATE], reviewer);
        assert_eq!(item(&plain, REVIEW_ITEM), review, "{reviewer:?}");
    }
    let owners = ("CODEOWNERS", "* @team\n");
    let baked_with_owners = card(&[CRATE, owners], Some(Level::Active));
    let shown = overlay(&baked_with_owners, &Inputs::with(Reviewer::None));
    let review = item(&shown, REVIEW_ITEM);
    assert_eq!(review.state, ItemState::Present);
    assert!(codeowners(&files_of(&review)));
}
