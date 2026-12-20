use crate::checks_ops::MAX_KEPT;
use notchling_engine::checks::model::Scorecard;
use notchling_engine::checks::repo::main_root;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

pub fn project_root(folder: &Path) -> PathBuf {
    let real = std::fs::canonicalize(folder).unwrap_or_else(|_| folder.to_path_buf());
    if !real.join(".git").is_file() {
        return real;
    }
    main_root(&real)
        .map(|main| std::fs::canonicalize(&main).unwrap_or(main))
        .filter(|main| main.is_dir())
        .unwrap_or(real)
}

pub fn project_label(label: &str) -> Option<String> {
    let folder = Path::new(label);
    folder
        .is_dir()
        .then(|| project_root(folder).display().to_string())
}

pub fn group_cards(
    cards: Vec<(String, Scorecard)>,
    root_of: &dyn Fn(&str) -> Option<String>,
) -> BTreeMap<String, Scorecard> {
    let mut grouped: BTreeMap<String, (bool, Scorecard)> = BTreeMap::new();
    for (key, card) in cards {
        let Some(root) = root_of(&key) else {
            continue;
        };
        let own = key == root;
        let newer = match grouped.get(&root) {
            None => true,
            Some((had_own, kept)) => {
                (card.scanned_at.as_ref(), own) > (kept.scanned_at.as_ref(), *had_own)
            }
        };
        if newer {
            let card = Scorecard {
                project: root.clone(),
                ..card
            };
            grouped.insert(root, (own, card));
        }
    }
    let mut kept: Vec<(String, Scorecard)> =
        grouped.into_iter().map(|(k, (_, c))| (k, c)).collect();
    kept.sort_by(|a, b| b.1.scanned_at.cmp(&a.1.scanned_at).then(a.0.cmp(&b.0)));
    kept.truncate(MAX_KEPT);
    kept.into_iter().collect()
}

#[cfg(all(test, unix))]
#[path = "projects_tests.rs"]
mod checks_projects_tests;
