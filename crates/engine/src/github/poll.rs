use super::model::Pull;
use super::types::Repo;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Clone, Default, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct PollState {
    #[serde(default)]
    seen: BTreeMap<String, BTreeMap<u64, String>>,
}

impl PollState {
    pub fn new() -> PollState {
        PollState::default()
    }

    pub fn from_json(text: &str) -> PollState {
        serde_json::from_str(text).unwrap_or_default()
    }

    pub fn to_json(&self) -> String {
        serde_json::to_string(self).unwrap_or_else(|_| "{}".into())
    }

    pub fn last_head(&self, repo: &Repo, number: u64) -> Option<&str> {
        self.seen
            .get(&repo.full())?
            .get(&number)
            .map(String::as_str)
    }

    pub fn new_heads(&self, repo: &Repo, pulls: &[Pull]) -> Vec<Pull> {
        pulls
            .iter()
            .filter(|p| self.last_head(repo, p.number) != Some(p.head_sha.as_str()))
            .cloned()
            .collect()
    }

    pub fn mark(&mut self, repo: &Repo, number: u64, head_sha: &str) {
        self.seen
            .entry(repo.full())
            .or_default()
            .insert(number, head_sha.into());
    }

    pub fn take_new_heads(&mut self, repo: &Repo, pulls: &[Pull]) -> Vec<Pull> {
        let fresh = self.new_heads(repo, pulls);
        for pull in &fresh {
            self.mark(repo, pull.number, &pull.head_sha);
        }
        fresh
    }

    pub fn forget_closed(&mut self, repo: &Repo, open: &[Pull]) {
        let Some(known) = self.seen.get_mut(&repo.full()) else {
            return;
        };
        known.retain(|number, _| open.iter().any(|p| p.number == *number));
        if known.is_empty() {
            self.seen.remove(&repo.full());
        }
    }
}
