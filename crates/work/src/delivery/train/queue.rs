use super::ready::eligible;
use super::types::{Member, ReadyPull};
use crate::delivery::config::Train;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

const CLEAN_TO_GROW: u32 = 5;
const GROW_BY: u32 = 2;

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Holds {
    pub project: Option<String>,
    pub prs: BTreeMap<u64, String>,
    pub pass: Option<Pass>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Pass {
    pub number: u64,
    pub reason: String,
}

impl Holds {
    pub fn passes(&self, number: u64) -> bool {
        self.pass
            .as_ref()
            .is_some_and(|p| p.number == number && self.project.as_ref() == Some(&p.reason))
    }

    pub fn is_held(&self, number: u64) -> bool {
        (self.project.is_some() && !self.passes(number)) || self.prs.contains_key(&number)
    }
}

pub fn order(pulls: &[ReadyPull], priority: &BTreeSet<u64>) -> Vec<ReadyPull> {
    let mut out = pulls.to_vec();
    out.sort_by_key(|p| {
        let first = p.priority || priority.contains(&p.number);
        (!first, p.ready_at, p.number)
    });
    out
}

pub fn queue(
    pulls: &[ReadyPull],
    holds: &Holds,
    ejected: &BTreeMap<u64, String>,
    priority: &BTreeSet<u64>,
) -> Vec<ReadyPull> {
    let kept: Vec<ReadyPull> = pulls
        .iter()
        .filter(|p| eligible(p).is_ok())
        .filter(|p| !holds.is_held(p.number))
        .filter(|p| ejected.get(&p.number) != Some(&p.head))
        .cloned()
        .collect();
    order(&kept, priority)
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Sizing {
    pub size: u32,
    pub clean: u32,
}

impl Sizing {
    pub fn start(cfg: &Train) -> Sizing {
        Sizing {
            size: cfg.batch,
            clean: 0,
        }
    }

    pub fn effective(&self, cfg: &Train) -> u32 {
        self.size.clamp(1, cfg.max_batch.max(1))
    }

    pub fn landed_clean(&mut self, cfg: &Train) {
        self.clean += 1;
        if self.clean >= CLEAN_TO_GROW {
            self.size = self.size.saturating_add(GROW_BY).min(cfg.max_batch.max(1));
            self.clean = 0;
        }
    }

    pub fn ejected(&mut self) {
        self.size = (self.size / 2).max(1);
        self.clean = 0;
    }

    pub fn failed(&mut self) {
        self.ejected();
    }
}

fn member(p: &ReadyPull) -> Member {
    Member {
        number: p.number,
        head: p.head.clone(),
    }
}

pub fn select(queue: &[ReadyPull], size: u32) -> Vec<Member> {
    let Some(first) = queue.first() else {
        return Vec::new();
    };
    if first.alone {
        return vec![member(first)];
    }
    let take = usize::try_from(size.max(1)).unwrap_or(1);
    queue
        .iter()
        .take_while(|p| !p.alone)
        .take(take)
        .map(member)
        .collect()
}
