mod parse;
mod render;
mod version;

#[cfg(test)]
mod parse_tests;
#[cfg(test)]
mod render_tests;
#[cfg(test)]
mod version_tests;

pub use parse::{parse, plain};
pub use render::{json, text};
pub use version::{compare, due, find, is_newer, top};

const CHANGELOG: &str = include_str!("../../../../CHANGELOG.md");

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Release {
    pub version: String,
    pub date: String,
    pub groups: Vec<Group>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Group {
    pub kind: Kind,
    pub items: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Kind {
    Added,
    Changed,
    Fixed,
    Removed,
    Deprecated,
    Security,
    Other(String),
}

impl Kind {
    pub fn key(&self) -> &'static str {
        match self {
            Kind::Added => "added",
            Kind::Changed => "changed",
            Kind::Fixed => "fixed",
            Kind::Removed => "removed",
            Kind::Deprecated => "deprecated",
            Kind::Security => "security",
            Kind::Other(_) => "other",
        }
    }

    pub fn title(&self) -> &str {
        match self {
            Kind::Added => "New",
            Kind::Changed => "Improved",
            Kind::Fixed => "Fixed",
            Kind::Removed => "Removed",
            Kind::Deprecated => "Deprecated",
            Kind::Security => "Security",
            Kind::Other(heading) if heading.trim().is_empty() => "More",
            Kind::Other(heading) => heading,
        }
    }
}

pub fn builtin() -> Vec<Release> {
    parse(CHANGELOG)
}
