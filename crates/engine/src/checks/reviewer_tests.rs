use super::files::MemFiles;
use super::model::{ItemCard, ItemState, Scorecard};
use super::reviewer::{level_word, Inputs, REVIEW_ITEM};
use super::*;
use crate::bots::model::Level;
use notchling_locale as t;

const CRATE: (&str, &str) = ("Cargo.toml", "[package]\nname = \"demo\"\n");

fn card(files: &[(&str, &str)], reviewer_bot: Option<Level>) -> Scorecard {
    scan_with(
        "demo",
        &MemFiles::new(files),
        &NoSpawn,
        &Inputs { reviewer_bot },
    )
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
    for level in [Level::Active, Level::ReviewOnly, Level::Watch] {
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
