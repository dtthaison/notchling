use std::collections::HashSet;

use notchling_engine::whatsnew::{self, Kind, Release};
use notchling_locale as t;

pub const CHANGELOG_URL: &str = "https://github.com/dtthaison/notchling/blob/main/CHANGELOG.md";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Section {
    pub title: String,
    pub items: Vec<String>,
}

#[derive(Clone, Debug)]
pub struct Model {
    top: Option<Release>,
    older: Vec<Release>,
    open: HashSet<String>,
}

impl Model {
    pub fn new(releases: Vec<Release>, current: &str) -> Model {
        let top = whatsnew::top(&releases, current).cloned();
        let start = top
            .as_ref()
            .and_then(|shown| releases.iter().position(|r| r.version == shown.version))
            .map_or(releases.len(), |i| i + 1);
        let older = releases
            .into_iter()
            .skip(start)
            .filter(|r| !whatsnew::is_newer(&r.version, current))
            .collect();
        Model {
            top,
            older,
            open: HashSet::new(),
        }
    }

    pub fn top(&self) -> Option<&Release> {
        self.top.as_ref()
    }

    pub fn older(&self) -> &[Release] {
        &self.older
    }

    pub fn is_empty(&self) -> bool {
        self.top.is_none()
    }

    pub fn is_top(&self, version: &str) -> bool {
        self.top
            .as_ref()
            .is_some_and(|shown| shown.version == version)
    }

    pub fn is_open(&self, version: &str) -> bool {
        self.is_top(version) || self.open.contains(version)
    }

    pub fn toggle(&mut self, version: &str) {
        if self.is_top(version) || !self.older.iter().any(|r| r.version == version) {
            return;
        }
        if !self.open.remove(version) {
            self.open.insert(version.to_owned());
        }
    }
}

pub fn heading(release: &Release) -> String {
    if release.date.is_empty() {
        release.version.clone()
    } else {
        format!("{} · {}", release.version, release.date)
    }
}

fn title(kind: &Kind) -> String {
    match kind {
        Kind::Added => t::chat::whats_new_new().to_owned(),
        Kind::Changed => t::chat::whats_new_improved().to_owned(),
        Kind::Fixed => t::chat::whats_new_fixed().to_owned(),
        Kind::Removed => t::chat::whats_new_removed().to_owned(),
        Kind::Deprecated => t::chat::whats_new_deprecated().to_owned(),
        Kind::Security => t::chat::whats_new_security().to_owned(),
        Kind::Other(heading) if heading.trim().is_empty() => t::chat::whats_new_more().to_owned(),
        Kind::Other(heading) => heading.clone(),
    }
}

pub fn sections(release: &Release) -> Vec<Section> {
    release
        .groups
        .iter()
        .map(|group| Section {
            title: title(&group.kind),
            items: group.items.iter().map(|i| whatsnew::plain(i)).collect(),
        })
        .collect()
}
