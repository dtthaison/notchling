use super::outputs_scan::has_secret;
use super::write_fence::protected_path;
use super::zone::{protected, ZoneSet};

pub const MAX_LINES: u64 = 400;
pub const MAX_FILES: usize = 15;

const LINK_MODE: &str = "120000";
const SUBMODULE_MODE: &str = "160000";
const PLAIN_MODE: &str = "100644";
const LOCK_NAMES: [&str; 12] = [
    "cargo.lock",
    "pubspec.lock",
    "package-lock.json",
    "yarn.lock",
    "pnpm-lock.yaml",
    "npm-shrinkwrap.json",
    "pipfile.lock",
    "poetry.lock",
    "uv.lock",
    "go.sum",
    "gemfile.lock",
    "composer.lock",
];

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub path: String,
    pub status: char,
    pub old_mode: String,
    pub new_mode: String,
    pub added: Option<u64>,
    pub deleted: Option<u64>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reason {
    Secret,
    Protected,
    TooManyLines,
    TooManyFiles,
    Binary,
    Link,
    ModeChange,
    Submodule,
    Lockfile,
}

impl Reason {
    pub fn code(self) -> &'static str {
        match self {
            Reason::Secret => "secret",
            Reason::Protected => "protected_path",
            Reason::TooManyLines => "too_many_lines",
            Reason::TooManyFiles => "too_many_files",
            Reason::Binary => "binary_file",
            Reason::Link => "link",
            Reason::ModeChange => "mode_change",
            Reason::Submodule => "submodule",
            Reason::Lockfile => "lockfile",
        }
    }

    pub fn is_size(self) -> bool {
        matches!(self, Reason::TooManyLines | Reason::TooManyFiles)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Finding {
    pub reason: Reason,
    pub path: Option<String>,
}

pub struct Scan<'a> {
    pub entries: &'a [Entry],
    pub added_text: &'a str,
    pub zones: Option<&'a ZoneSet>,
    pub named: &'a [String],
}

pub(super) fn named_lockfile(path: &str) -> bool {
    let name = path
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or(path)
        .to_lowercase();
    LOCK_NAMES.contains(&name.as_str())
}

fn lockfile(path: &str) -> bool {
    named_lockfile(path) || path.to_lowercase().ends_with(".lock")
}

fn at(reason: Reason, path: &str) -> Finding {
    Finding {
        reason,
        path: Some(path.to_string()),
    }
}

pub(super) fn lines_of<'a>(entries: impl IntoIterator<Item = &'a Entry>) -> u64 {
    entries
        .into_iter()
        .map(|e| e.added.unwrap_or(0).saturating_add(e.deleted.unwrap_or(0)))
        .fold(0, u64::saturating_add)
}

pub fn scan(input: &Scan<'_>) -> Vec<Finding> {
    let mut out: Vec<Finding> = Vec::new();
    let mut push = |finding: Finding| {
        if !out.contains(&finding) {
            out.push(finding);
        }
    };
    if input.entries.len() > MAX_FILES {
        push(Finding {
            reason: Reason::TooManyFiles,
            path: None,
        });
    }
    if lines_of(input.entries) > MAX_LINES {
        push(Finding {
            reason: Reason::TooManyLines,
            path: None,
        });
    }
    let mut existing: Vec<&str> = Vec::new();
    let mut adds: Vec<&str> = Vec::new();
    for e in input.entries {
        let path = e.path.as_str();
        if e.added.is_none() {
            push(at(Reason::Binary, path));
        }
        let mode = [e.old_mode.as_str(), e.new_mode.as_str()];
        if mode.contains(&LINK_MODE) {
            push(at(Reason::Link, path));
        } else if mode.contains(&SUBMODULE_MODE) || path.ends_with(".gitmodules") {
            push(at(Reason::Submodule, path));
        } else if (e.status == 'A' && e.new_mode != PLAIN_MODE)
            || (e.status != 'A' && e.status != 'D' && e.old_mode != e.new_mode)
        {
            push(at(Reason::ModeChange, path));
        }
        if lockfile(path) {
            push(at(Reason::Lockfile, path));
        }
        if protected_path(path) {
            push(at(Reason::Protected, path));
        } else if e.status == 'A' {
            adds.push(path);
        } else {
            existing.push(path);
        }
    }
    for path in protected(input.zones, &existing, &adds) {
        if !input.named.contains(&path) {
            push(at(Reason::Protected, &path));
        }
    }
    if has_secret(input.added_text) {
        push(Finding {
            reason: Reason::Secret,
            path: None,
        });
    }
    out
}

#[cfg(test)]
#[path = "diff_scan_tests.rs"]
mod tests;
