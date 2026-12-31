use notchling_engine::delegate::claude_account::AUTO;
use serde::{Deserialize, Serialize};

use super::def::{Brain, BrainUse};
use super::turns::BrainEvent;

pub use super::turn_log::Choice;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Hold {
    pub tool: String,
    pub account: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    pub until: i64,
}

impl Hold {
    fn covers(&self, c: &Choice, now: i64) -> bool {
        self.until > now
            && self.tool == c.tool
            && self.account == c.account
            && self.model.as_deref().is_none_or(|m| m == c.model)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Move {
    Stay,
    Took { held: Choice, until: i64 },
    Back,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BrainPick {
    Use {
        choice: Box<Choice>,
        moved: Box<Move>,
    },
    Wait {
        until: i64,
    },
    NoBrain,
}

fn held_until(c: &Choice, holds: &[Hold], now: i64) -> Option<i64> {
    holds
        .iter()
        .filter(|h| h.covers(c, now))
        .map(|h| h.until)
        .max()
}

pub fn soonest(candidates: &[Choice], holds: &[Hold], now: i64) -> Option<i64> {
    candidates
        .iter()
        .filter_map(|c| held_until(c, holds, now))
        .min()
}

pub fn pick(candidates: &[Choice], holds: &[Hold], last: Option<&str>, now: i64) -> BrainPick {
    let Some(first) = candidates.first() else {
        return BrainPick::NoBrain;
    };
    let held_until = |c: &Choice| held_until(c, holds, now);
    let Some(choice) = candidates.iter().find(|c| held_until(c).is_none()) else {
        let until = soonest(candidates, holds, now).unwrap_or(now);
        return BrainPick::Wait { until };
    };
    let moved = if choice == first {
        match last {
            Some(k) if k != first.key() => Move::Back,
            _ => Move::Stay,
        }
    } else if last == Some(choice.key().as_str()) {
        Move::Stay
    } else {
        Move::Took {
            held: first.clone(),
            until: held_until(first).unwrap_or(now),
        }
    };
    BrainPick::Use {
        choice: Box::new(choice.clone()),
        moved: Box::new(moved),
    }
}

pub fn spare(candidates: &[Choice], holds: &[Hold], first: &Choice, now: i64) -> Vec<Choice> {
    candidates
        .iter()
        .skip_while(|c| *c != first)
        .skip(1)
        .filter(|c| !holds.iter().any(|h| h.covers(c, now)))
        .cloned()
        .collect()
}

pub fn settled(refused: &[(Choice, BrainEvent)]) -> Option<&(Choice, BrainEvent)> {
    refused
        .iter()
        .filter_map(|end| match end.1 {
            BrainEvent::Limit { reset_at } => Some((reset_at, end)),
            _ => None,
        })
        .min_by_key(|(reset_at, _)| (reset_at.is_none(), *reset_at))
        .map(|(_, end)| end)
        .or_else(|| refused.first())
}

pub fn narrow(pool: &[Choice], brain: &Brain) -> Vec<Choice> {
    if brain.using == BrainUse::Delegation {
        return pool.to_vec();
    }
    let mut out: Vec<Choice> = Vec::new();
    for tool in &brain.tools {
        if tool.accounts.is_empty() {
            out.extend(pool.iter().filter(|c| c.tool == tool.name).cloned());
            continue;
        }
        for account in &tool.accounts {
            let fits =
                |c: &&Choice| c.tool == tool.name && (&c.account == account || c.account == AUTO);
            if let Some(c) = pool.iter().find(fits) {
                out.push(Choice {
                    account: account.clone(),
                    ..c.clone()
                });
            }
        }
    }
    out
}
