use super::model::{Evidence, ItemCard, ItemState};
use super::MAX_EVIDENCE;
use crate::bots::model::Level;
use notchling_locale as t;

pub const REVIEW_ITEM: &str = "review";

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Inputs {
    pub reviewer_bot: Option<Level>,
}

impl Inputs {
    pub fn reviewer_on(&self) -> Option<Level> {
        self.reviewer_bot.filter(|level| *level != Level::Off)
    }
}

pub fn level_word(level: Level) -> &'static str {
    match level {
        Level::Active => t::bots::board_level_active(),
        Level::ReviewOnly => t::bots::board_level_review_only(),
        Level::Watch => t::bots::board_level_watch(),
        Level::Off => t::bots::board_level_off(),
    }
}

pub fn reviewer_evidence(level: Level) -> Evidence {
    Evidence {
        file: t::settings::checks_review_bot().to_string(),
        line: None,
        text: Some(level_word(level).to_string()),
    }
}

pub fn apply(card: &mut ItemCard, inputs: &Inputs) {
    if card.item != REVIEW_ITEM {
        return;
    }
    let Some(level) = inputs.reviewer_on() else {
        return;
    };
    card.state = ItemState::Present;
    card.evidence.insert(0, reviewer_evidence(level));
    card.evidence.truncate(MAX_EVIDENCE);
}
