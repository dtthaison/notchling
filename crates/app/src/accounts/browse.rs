use crate::acting::Control;
use crate::switches::Switches;

use super::flows::AddPanel;
use crate::sheets::layout;

use super::limits::{Fill, LimitLine, Zone};
use super::model::{page, tabs, title_of, AccountRow, Page, RowContent, AGENT, CLAUDE_CODE};
use super::store::Snapshot;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Filter {
    All,
    Provider(String),
    InUse,
    NearLimit,
    SignedOut,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Side {
    Accounts(Filter),
    TokenCost,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    pub row: AccountRow,
    pub signed_out: bool,
    pub near_limit: bool,
    pub lanes: Vec<String>,
}

impl Entry {
    pub fn key(&self) -> String {
        key(&self.row.provider, &self.row.id)
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Counts {
    pub all: usize,
    pub providers: Vec<(String, usize)>,
    pub in_use: usize,
    pub near_limit: usize,
    pub signed_out: usize,
}

pub fn key(provider: &str, id: &str) -> String {
    format!("{provider}-{id}")
}

fn signed_out(s: &Snapshot, provider: &str, id: &str) -> bool {
    if provider == CLAUDE_CODE {
        return s
            .claude
            .accounts
            .iter()
            .any(|a| a.id == id && a.needs_login);
    }
    s.providers
        .providers
        .iter()
        .filter(|p| p.id == provider)
        .flat_map(|p| p.accounts.iter())
        .any(|a| a.id == id && a.needs_login)
}

fn lines(row: &AccountRow) -> impl Iterator<Item = &LimitLine> {
    let groups = match &row.content {
        RowContent::Limits(groups) => groups.as_slice(),
        _ => &[],
    };
    groups.iter().flat_map(|g| g.lines.iter())
}

fn heat(fill: Fill) -> u8 {
    match fill {
        Fill::Fine => 0,
        Fill::Warm => 1,
        Fill::Hot => 2,
    }
}

pub fn near_limit(row: &AccountRow) -> bool {
    lines(row).any(|l| l.fill != Fill::Fine)
}

pub fn mark(row: &AccountRow) -> Option<&LimitLine> {
    lines(row).fold(None, |worst: Option<&LimitLine>, line| match worst {
        Some(w) if heat(w.fill) >= heat(line.fill) => Some(w),
        _ => Some(line),
    })
}

fn lanes_of(s: &Snapshot, row: &AccountRow) -> Vec<String> {
    if row.provider != CLAUDE_CODE {
        return Vec::new();
    }
    s.lanes
        .iter()
        .filter(|l| l.account_id.as_deref() == Some(row.id.as_str()))
        .map(|l| l.name.clone())
        .collect()
}

pub fn providers(s: &Snapshot) -> Vec<String> {
    tabs(s).into_iter().map(|t| t.id).collect()
}

pub fn pages(s: &Snapshot, switches: &Switches, busy: bool, now: f64, zone: Zone) -> Vec<Page> {
    providers(s)
        .iter()
        .filter(|id| id.as_str() != AGENT)
        .map(|id| page(id, s, switches, busy, now, zone))
        .collect()
}

pub fn entries(s: &Snapshot, pages: &[Page]) -> Vec<Entry> {
    pages
        .iter()
        .flat_map(|p| p.rows.iter())
        .map(|row| Entry {
            signed_out: signed_out(s, &row.provider, &row.id),
            near_limit: near_limit(row),
            lanes: lanes_of(s, row),
            row: row.clone(),
        })
        .collect()
}

pub fn keeps(entry: &Entry, filter: &Filter) -> bool {
    match filter {
        Filter::All => true,
        Filter::Provider(id) => entry.row.provider == *id,
        Filter::InUse => entry.row.in_use,
        Filter::NearLimit => entry.near_limit,
        Filter::SignedOut => entry.signed_out,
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

fn rank(entry: &Entry, words: &[String]) -> Option<u8> {
    let email = entry.row.email.to_lowercase();
    let subtitle = entry.row.subtitle.to_lowercase();
    let lanes = entry.lanes.join(" ").to_lowercase();
    let provider = title_of(&entry.row.provider).to_lowercase();
    let mut worst = 0;
    for word in words {
        let word = word.as_str();
        let found = if email.starts_with(word) {
            0
        } else if email.contains(word) {
            1
        } else if subtitle.contains(word) || lanes.contains(word) {
            2
        } else if provider.contains(word) {
            3
        } else {
            return None;
        };
        worst = worst.max(found);
    }
    Some(worst)
}

pub fn visible(entries: &[Entry], filter: &Filter, query: &str) -> Vec<usize> {
    let words = words(query);
    let mut hits: Vec<(u8, usize)> = entries
        .iter()
        .enumerate()
        .filter(|(_, entry)| keeps(entry, filter))
        .filter_map(|(index, entry)| rank(entry, &words).map(|rank| (rank, index)))
        .collect();
    hits.sort();
    hits.into_iter().map(|(_, index)| index).collect()
}

pub fn counts(entries: &[Entry], providers: &[String], endpoints: usize) -> Counts {
    let of = |filter: Filter| entries.iter().filter(|e| keeps(e, &filter)).count();
    Counts {
        all: entries.len(),
        providers: providers
            .iter()
            .map(|id| {
                let n = if id == AGENT {
                    endpoints
                } else {
                    of(Filter::Provider(id.clone()))
                };
                (id.clone(), n)
            })
            .collect(),
        in_use: of(Filter::InUse),
        near_limit: of(Filter::NearLimit),
        signed_out: of(Filter::SignedOut),
    }
}

pub fn picked(entries: &[Entry], shown: &[usize], selected: Option<&str>) -> Option<usize> {
    let kept = selected.and_then(|key| {
        shown
            .iter()
            .copied()
            .find(|i| entries.get(*i).is_some_and(|e| e.key() == key))
    });
    kept.or_else(|| shown.first().copied())
}

pub fn add_provider(filter: &Filter, picked: Option<&Entry>) -> String {
    match (filter, picked) {
        (Filter::Provider(id), _) => id.clone(),
        (_, Some(entry)) => entry.row.provider.clone(),
        _ => CLAUDE_CODE.to_owned(),
    }
}

pub fn add_control(panel: Option<&AddPanel>) -> Control {
    match panel {
        Some(AddPanel::Idle { add, .. }) => *add,
        Some(AddPanel::Added { .. } | AddPanel::Failed { .. }) => Control {
            enabled: true,
            tooltip: None,
        },
        _ => Control {
            enabled: false,
            tooltip: None,
        },
    }
}

fn in_flight(panel: &AddPanel) -> bool {
    matches!(panel, AddPanel::Waiting { .. } | AddPanel::Saving)
}

pub fn sign_in_panel(pages: &[Page]) -> Option<(&str, &AddPanel)> {
    pages
        .iter()
        .find(|p| in_flight(&p.add))
        .or_else(|| {
            pages
                .iter()
                .find(|p| !matches!(p.add, AddPanel::Idle { .. }))
        })
        .map(|p| (p.provider.as_str(), &p.add))
}

pub fn add_button(
    cost: bool,
    filter: &Filter,
    picked: Option<&Entry>,
    pages: &[Page],
) -> (String, Control) {
    let provider = add_provider(filter, picked);
    let held = Control {
        enabled: false,
        tooltip: None,
    };
    let control = if cost {
        held
    } else if provider == AGENT {
        Control {
            enabled: true,
            tooltip: None,
        }
    } else if pages.iter().any(|p| in_flight(&p.add)) {
        held
    } else {
        add_control(
            pages
                .iter()
                .find(|p| p.provider == provider)
                .map(|p| &p.add),
        )
    };
    (provider, control)
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Panes {
    pub sidebar: Option<f32>,
    pub details: Option<f32>,
    pub strip: bool,
    pub inline_details: bool,
}

pub fn panes(width: f32, listing: bool) -> Panes {
    let c = layout::columns(width.min(layout::THREE_PART.0), true, listing);
    Panes {
        sidebar: c.sidebar,
        details: c.details,
        strip: c.sidebar.is_none(),
        inline_details: listing && c.details.is_none(),
    }
}

#[cfg(test)]
#[path = "browse_tests.rs"]
mod tests;
