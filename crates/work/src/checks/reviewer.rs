use super::model::{Evidence, ItemCard, ItemState, LayerState, Scorecard, Summary};
use super::{layer_state, MAX_EVIDENCE};
use crate::bots::model::Level;
use notchling_locale as t;

pub const REVIEW_ITEM: &str = "review";

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Reviewer {
    #[default]
    None,
    Unknown,
    BotsOff(Level),
    On(Level),
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Inputs {
    pub reviewer: Reviewer,
}

impl Inputs {
    pub fn with(reviewer: Reviewer) -> Inputs {
        Inputs { reviewer }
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

fn line(text: String) -> Evidence {
    Evidence {
        file: t::settings::checks_review_bot().to_string(),
        line: None,
        text: Some(text),
    }
}

pub fn reviewer_evidence(level: Level) -> Evidence {
    line(level_word(level).to_string())
}

pub fn apply(card: &mut ItemCard, inputs: &Inputs) {
    if card.item != REVIEW_ITEM {
        return;
    }
    let name = t::settings::checks_review_bot();
    let before = card.evidence.len();
    card.evidence.retain(|e| e.file != name);
    if card.evidence.len() < before && card.evidence.is_empty() {
        card.state = ItemState::Missing;
    }
    let note = match inputs.reviewer {
        Reviewer::None | Reviewer::On(Level::Off) | Reviewer::BotsOff(Level::Off) => return,
        Reviewer::On(Level::Watch) | Reviewer::BotsOff(Level::Watch) => {
            t::settings::checks_review_bot_watch(level_word(Level::Watch))
        }
        Reviewer::On(level) => {
            card.state = ItemState::Present;
            card.evidence.insert(0, reviewer_evidence(level));
            card.evidence.truncate(MAX_EVIDENCE);
            return;
        }
        Reviewer::BotsOff(level) => t::settings::checks_review_bot_bots_off(level_word(level)),
        Reviewer::Unknown => t::settings::checks_review_bot_unknown().to_string(),
    };
    if card.state != ItemState::Present {
        card.evidence.insert(0, line(note));
        card.evidence.truncate(MAX_EVIDENCE);
    }
}

pub fn overlay(card: &Scorecard, inputs: &Inputs) -> Scorecard {
    let mut card = card.clone();
    for layer in &mut card.layers {
        for item in &mut layer.items {
            apply(item, inputs);
        }
        layer.state = layer_state(&layer.items);
    }
    let states: Vec<LayerState> = card.layers.iter().map(|l| l.state).collect();
    let count = |state: LayerState| states.iter().filter(|s| **s == state).count() as u32;
    card.summary = Summary {
        good: count(LayerState::Good),
        partial: count(LayerState::Partial),
        of: states.len() as u32,
    };
    card
}
