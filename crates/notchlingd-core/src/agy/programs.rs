use crate::layout::Layout;
use crate::process_facts;
use notchling_engine::contract::antigravity::caller as agy_caller;
use notchling_engine::tools::agy::summaries::Row;
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;

const MAX_SCAN: usize = 16_384;
const APP: [&str; 2] = ["antigravity", "language_server"];
const FOLDERS_SHOW: bool = cfg!(target_os = "macos");

pub type Held = Arc<dyn Fn() -> Option<HashSet<String>> + Send + Sync>;

#[derive(Clone)]
pub struct Programs {
    pub cli: Held,
    pub app: Held,
}

impl Programs {
    pub fn unknown() -> Programs {
        Programs {
            cli: Arc::new(|| None),
            app: Arc::new(|| None),
        }
    }

    pub fn for_layout(layout: &Layout) -> Programs {
        if layout.fixture {
            return Programs::unknown();
        }
        Programs::looking(&layout.antigravity_dir(), Some(std::process::id()))
    }

    pub fn of_this_machine(cli_root: &Path) -> Programs {
        Programs::looking(cli_root, None)
    }

    fn looking(cli_root: &Path, own: Option<u32>) -> Programs {
        let root = cli_root.to_path_buf();
        Programs {
            cli: Arc::new(move || held_by_cli(&root, own)),
            app: Arc::new(held_by_app),
        }
    }
}

pub fn without_ended(mut rows: Vec<Row>, held: &Held) -> Vec<Row> {
    if !rows.iter().any(|row| row.running) {
        return rows;
    }
    if let Some(held) = held() {
        for row in &mut rows {
            row.running &= held.contains(&row.id);
        }
    }
    rows
}

pub(crate) fn is_cli(name: Option<&str>) -> bool {
    agy_caller::is_cli_name(name)
}

pub(crate) fn session_in(root: &Path, file: &Path) -> Option<String> {
    agy_caller::session_in(root, file)
}

pub(crate) fn cli_pids() -> Option<Vec<u32>> {
    let pids = process_facts::own_pids(MAX_SCAN)?;
    Some(
        pids.into_iter()
            .filter(|pid| is_cli(process_facts::command(*pid).as_deref()))
            .collect(),
    )
}

fn held_in(
    root: &Path,
    programs: impl Iterator<Item = Option<Vec<PathBuf>>>,
    folders_show: bool,
) -> Option<HashSet<String>> {
    let mut held = HashSet::new();
    for files in programs {
        let sessions: Vec<String> = files?
            .iter()
            .filter_map(|file| session_in(root, file))
            .collect();
        if sessions.is_empty() && !folders_show {
            return None;
        }
        held.extend(sessions);
    }
    Some(held)
}

fn held_by_cli(root: &Path, own: Option<u32>) -> Option<HashSet<String>> {
    let root = std::fs::canonicalize(root).ok()?;
    let programs = process_facts::own_pids(MAX_SCAN)?
        .into_iter()
        .filter(|pid| is_cli(process_facts::command(*pid).as_deref()))
        .filter(|pid| own.is_none() || process_facts::parent(*pid) != own)
        .map(process_facts::open_files);
    held_in(&root, programs, FOLDERS_SHOW)
}

fn is_app(name: &str) -> bool {
    let name = name.to_ascii_lowercase();
    APP.iter().any(|app| name.starts_with(app))
}

fn held_by_app() -> Option<HashSet<String>> {
    let open = process_facts::own_pids(MAX_SCAN)?
        .into_iter()
        .any(|pid| process_facts::command(pid).is_some_and(|name| is_app(&name)));
    (!open).then(HashSet::new)
}

#[cfg(test)]
#[path = "programs_tests.rs"]
mod tests;
