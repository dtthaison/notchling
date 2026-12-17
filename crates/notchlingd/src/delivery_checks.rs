use notchling_engine::checks::approvals::{Approval, Approvals};
use notchling_engine::checks::config as checks_config;
use notchling_engine::checks::ledger::Ledger;
use notchling_engine::checks::repo::{main_root, repo_of};
use notchling_engine::delivery::config::Config;
use notchling_engine::delivery::from_checks::{self, folder_key, Inputs, Resolved};
use notchling_engine::github::Repo;
use std::path::Path;

pub(crate) fn absolute(folder: &str) -> bool {
    let key = folder_key(folder);
    let bytes = key.as_bytes();
    let drive = bytes.len() >= 3
        && bytes[0].is_ascii_alphabetic()
        && bytes[1] == b':'
        && bytes[2] == b'/';
    (key.starts_with('/') || drive) && !key.split('/').any(|part| part == "..")
}

pub(crate) fn folder_for(
    approvals: &[Approval],
    repo: &str,
    slug_of: &dyn Fn(&Path) -> Option<String>,
    main_of: &dyn Fn(&Path) -> Option<String>,
) -> Option<String> {
    let mut folders: Vec<String> = approvals.iter().map(|a| a.project.clone()).collect();
    folders.sort();
    folders.dedup();
    let mut found: Option<String> = None;
    for folder in folders {
        let path = Path::new(&folder);
        if !absolute(&folder) {
            continue;
        }
        let Some(slug) = slug_of(path) else {
            continue;
        };
        if !slug.eq_ignore_ascii_case(repo) {
            continue;
        }
        if main_of(path).is_some_and(|main| folder_key(&main) == folder_key(&folder)) {
            return Some(folder);
        }
        found.get_or_insert(folder);
    }
    found
}

fn disk_main(path: &Path) -> Option<String> {
    main_root(path).map(|p| p.display().to_string())
}

pub(crate) fn resolve(data_dir: &Path, repo: &Repo) -> Resolved {
    let approvals = Approvals::new(data_dir).all();
    let full = repo.full();
    let folder = folder_for(&approvals, &full, &repo_of, &disk_main);
    let rows = Ledger::new(data_dir).rows(None);
    let loaded = folder.as_ref().map(|f| checks_config::load(Path::new(f)));
    from_checks::resolve(&Inputs {
        repo: &full,
        folder: folder.as_deref(),
        checks: loaded.as_ref(),
        approvals: &approvals,
        ledger: &rows,
    })
}

pub(crate) fn applied(data_dir: &Path, repo: &Repo, mut config: Config) -> Config {
    from_checks::apply(&mut config, &resolve(data_dir, repo));
    config
}

#[cfg(test)]
#[path = "delivery_checks_tests.rs"]
mod delivery_checks_tests;
