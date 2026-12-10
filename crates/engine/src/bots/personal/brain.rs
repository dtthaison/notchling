use serde::{Deserialize, Serialize};

use super::def::{Brain, BrainUse};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Choice {
    pub tool: String,
    pub account: String,
    pub model: String,
    pub effort: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub window: Option<u64>,
}

impl Choice {
    pub fn key(&self) -> String {
        format!("{}:{}", self.tool, self.account)
    }
}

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

pub fn pick(candidates: &[Choice], holds: &[Hold], last: Option<&str>, now: i64) -> BrainPick {
    let Some(first) = candidates.first() else {
        return BrainPick::NoBrain;
    };
    let held_until = |c: &Choice| {
        holds
            .iter()
            .filter(|h| h.covers(c, now))
            .map(|h| h.until)
            .max()
    };
    let Some(choice) = candidates.iter().find(|c| held_until(c).is_none()) else {
        let until = candidates
            .iter()
            .filter_map(held_until)
            .min()
            .unwrap_or(now);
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
            if let Some(c) = pool
                .iter()
                .find(|c| c.tool == tool.name && &c.account == account)
            {
                out.push(c.clone());
            }
        }
    }
    out
}
