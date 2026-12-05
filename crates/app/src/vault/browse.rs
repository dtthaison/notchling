use std::collections::BTreeMap;

use notchling_engine::vault::entry::{Kind, VaultEntry};
use notchling_engine::vault::expiry::{self, Status, RENEW_SOON_DAYS};

use super::list::kind_label;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Filter {
    All,
    Logins,
    Tokens,
    RenewSoon,
    AsksEachTime,
    Organization(String),
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Counts {
    pub all: usize,
    pub logins: usize,
    pub tokens: usize,
    pub renew_soon: usize,
    pub asks: usize,
}

fn renews_soon(entry: &VaultEntry, today: i64) -> bool {
    let status = entry
        .expires
        .as_deref()
        .and_then(|day| expiry::status(day, today));
    match status {
        Some(Status::Expired | Status::Today) => true,
        Some(Status::InDays(days)) => days <= RENEW_SOON_DAYS,
        None => false,
    }
}

pub fn keeps(entry: &VaultEntry, filter: &Filter, today: i64) -> bool {
    match filter {
        Filter::All => true,
        Filter::Logins => matches!(entry.kind, Kind::Login),
        Filter::Tokens => matches!(entry.kind, Kind::Token),
        Filter::RenewSoon => renews_soon(entry, today),
        Filter::AsksEachTime => entry.asks(),
        Filter::Organization(id) => {
            entry.organization.as_deref().map(str::trim) == Some(id.as_str())
        }
    }
}

fn words(query: &str) -> Vec<String> {
    query
        .trim()
        .to_lowercase()
        .split_whitespace()
        .map(str::to_owned)
        .collect()
}

fn rank(entry: &VaultEntry, words: &[String]) -> Option<u8> {
    let name = entry.name.to_lowercase();
    let url = entry.url.as_deref().unwrap_or_default().to_lowercase();
    let host = entry.host().unwrap_or_default().to_lowercase();
    let note = entry.note.to_lowercase();
    let mut worst = 0;
    for word in words {
        let word = word.as_str();
        let found = if name.starts_with(word) {
            0
        } else if name.contains(word) {
            1
        } else if host.contains(word) || url.contains(word) {
            2
        } else if note.contains(word) {
            3
        } else {
            return None;
        };
        worst = worst.max(found);
    }
    Some(worst)
}

pub fn visible(entries: &[VaultEntry], filter: &Filter, query: &str, today: i64) -> Vec<usize> {
    let words = words(query);
    let mut hits: Vec<(u8, usize)> = entries
        .iter()
        .enumerate()
        .filter(|(_, entry)| keeps(entry, filter, today))
        .filter_map(|(index, entry)| rank(entry, &words).map(|rank| (rank, index)))
        .collect();
    hits.sort();
    hits.into_iter().map(|(_, index)| index).collect()
}

pub fn counts(entries: &[VaultEntry], today: i64) -> Counts {
    let of = |filter: Filter| entries.iter().filter(|e| keeps(e, &filter, today)).count();
    Counts {
        all: entries.len(),
        logins: of(Filter::Logins),
        tokens: of(Filter::Tokens),
        renew_soon: of(Filter::RenewSoon),
        asks: of(Filter::AsksEachTime),
    }
}

pub fn organizations(entries: &[VaultEntry]) -> Vec<(String, usize)> {
    let mut found: BTreeMap<String, usize> = BTreeMap::new();
    for id in entries
        .iter()
        .filter_map(|e| e.organization.as_deref().map(str::trim))
        .filter(|id| !id.is_empty())
    {
        *found.entry(id.to_owned()).or_default() += 1;
    }
    found.into_iter().collect()
}

pub fn organization_label(id: &str) -> String {
    let mut chars = id.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().chain(chars).collect(),
        None => String::new(),
    }
}

pub fn subtitle(entry: &VaultEntry) -> String {
    entry
        .host()
        .filter(|host| !host.is_empty())
        .unwrap_or_else(|| kind_label(entry.kind).to_owned())
}

#[cfg(test)]
#[path = "browse_tests.rs"]
mod tests;
