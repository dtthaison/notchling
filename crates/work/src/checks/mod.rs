pub mod approvals;
pub use notchling_engine::checks::build_files;
pub use notchling_engine::checks::card;
pub use notchling_engine::checks::catalogue;
pub use notchling_engine::checks::ci;
pub use notchling_engine::checks::config;
pub mod bot_box;
mod ci_runs;
mod ci_walk;
#[cfg(unix)]
pub mod clear;
pub mod corrections;
pub mod detect;
pub mod draft;
pub mod evals;
pub mod features;
pub mod features_draft;
pub use notchling_engine::checks::files;
pub mod gate;
pub use notchling_engine::checks::gate_limits;
pub mod last_runs;
pub mod ledger;
pub mod lessons;
pub mod limits;
mod lint_runs;
mod linters;
pub use notchling_engine::checks::model;
pub mod nightly;
pub mod packages;
pub mod pending_gate;
pub mod pids;
mod plain;
#[cfg(unix)]
mod procs;
pub use notchling_engine::checks::repo;
pub mod repro_box;
pub mod reviewer;
pub mod rules;
pub mod runner;
pub mod saved;
pub use notchling_engine::checks::turn_end;
pub use notchling_engine::checks::turn_gate;
pub mod setup_branch;
pub mod turn_gate_judge;
pub mod undo;
pub mod upgrades;
pub mod warm;
pub mod write_under;
mod yaml_tree;

use std::collections::BTreeMap;
use std::path::Path;

use notchling_engine::tools::acp::process::{Spawned, Spawner};

use catalogue::{ItemDef, CATALOGUE};
use detect::{evaluate, is_ci, package_scopes, repo_scope, unsure};
use files::{DiskFiles, Files};
use model::{
    Evidence, FileKind, ItemCard, ItemState, Layer, LayerCard, LayerState, PackageCard,
    PackageItem, Scorecard, Stack, Summary, DETECTOR_VERSION,
};
use packages::{extension, is_fixture, Package};

pub fn item_title(id: &str) -> Option<&'static str> {
    catalogue::item_def(id)?;
    notchling_locale::lookup(&format!("settings-checks-item-{id}")).map(|text| text.get())
}

pub const MAX_EVIDENCE: usize = 5;
pub const MAX_KINDS: usize = 6;

pub struct NoSpawn;

impl Spawner for NoSpawn {
    fn spawn(&self, program: &str, _args: &[String], _folder: &str) -> Result<Spawned, String> {
        Err(format!("checks never runs {program}"))
    }
}

pub fn scan_dir(root: &Path) -> Scorecard {
    scan(&root.display().to_string(), &DiskFiles::new(root), &NoSpawn)
}

pub fn scan(project: &str, files: &dyn Files, spawner: &dyn Spawner) -> Scorecard {
    scan_with(project, files, spawner, &reviewer::Inputs::default())
}

pub fn scan_with(
    project: &str,
    files: &dyn Files,
    _spawner: &dyn Spawner,
    inputs: &reviewer::Inputs,
) -> Scorecard {
    let listing = files.list();
    let mut paths: Vec<String> = listing
        .paths
        .into_iter()
        .filter(|p| !is_fixture(p))
        .collect();
    paths.sort();
    paths.dedup();
    let ci: Vec<String> = paths.iter().filter(|p| is_ci(p)).cloned().collect();
    let found = packages::find(&paths, files);
    let mut per_package: PackageResults = Vec::new();
    for (package, scope) in found.iter().zip(package_scopes(&found, &paths, &ci)) {
        let results = CATALOGUE
            .iter()
            .filter(|d| !d.repo)
            .map(|d| {
                let (state, evidence) = evaluate(d, &scope, files);
                (d, state, evidence)
            })
            .collect();
        per_package.push((package, results));
    }
    let repo = repo_scope(&paths, &ci);
    let mut cards: Vec<(Layer, ItemCard)> = Vec::new();
    for def in CATALOGUE {
        let card = if def.repo {
            let (state, evidence) = evaluate(def, &repo, files);
            let whole = state == ItemState::Present;
            let mut card = ItemCard {
                item: def.id.to_string(),
                core: def.core,
                state,
                evidence,
                packages_with: None,
                packages_of: None,
                unsure: (!whole).then(|| unsure(def, &repo, files)).flatten(),
            };
            reviewer::apply(&mut card, inputs);
            card
        } else {
            combine(def, &per_package)
        };
        cards.push((def.layer, card));
    }
    let layers: Vec<LayerCard> = Layer::ALL
        .iter()
        .map(|layer| {
            let items: Vec<ItemCard> = cards
                .iter()
                .filter(|(l, _)| l == layer)
                .map(|(_, c)| c.clone())
                .collect();
            LayerCard {
                id: *layer,
                state: layer_state(&items),
                items,
            }
        })
        .collect();
    let mut stacks: Vec<Stack> = found.iter().map(|p| p.stack).collect();
    stacks.sort();
    stacks.dedup();
    let summary = Summary {
        good: layers
            .iter()
            .filter(|l| l.state == LayerState::Good)
            .count() as u32,
        partial: layers
            .iter()
            .filter(|l| l.state == LayerState::Partial)
            .count() as u32,
        of: layers.len() as u32,
    };
    let packages = per_package
        .iter()
        .map(|(p, results)| PackageCard {
            path: if p.dir.is_empty() {
                ".".to_string()
            } else {
                p.dir.clone()
            },
            stack: p.stack,
            items: results
                .iter()
                .map(|(d, state, _)| PackageItem {
                    item: d.id.to_string(),
                    state: *state,
                })
                .collect(),
        })
        .collect();
    Scorecard {
        project: project.to_string(),
        scanned_at: None,
        detector_version: DETECTOR_VERSION,
        stacks,
        packages,
        layers,
        summary,
        gate_ready: false,
        files_cut: listing.cut,
        seen: if found.is_empty() {
            kinds(&paths)
        } else {
            Vec::new()
        },
    }
}

fn kinds(paths: &[String]) -> Vec<FileKind> {
    let mut counts: BTreeMap<String, u32> = BTreeMap::new();
    for path in paths {
        if path.split('/').any(|part| part.starts_with('.')) {
            continue;
        }
        if let Some(extension) = extension(path) {
            *counts
                .entry(format!(".{}", extension.to_ascii_lowercase()))
                .or_default() += 1;
        }
    }
    let mut kinds: Vec<FileKind> = counts
        .into_iter()
        .map(|(kind, files)| FileKind { kind, files })
        .collect();
    kinds.sort_by_key(|k| std::cmp::Reverse(k.files));
    kinds.truncate(MAX_KINDS);
    kinds
}

type ItemResult<'a> = (&'a ItemDef, ItemState, Vec<Evidence>);
type PackageResults<'a> = Vec<(&'a Package, Vec<ItemResult<'a>>)>;

fn combine(def: &ItemDef, per_package: &PackageResults) -> ItemCard {
    let mut with = 0u32;
    let mut partial = 0u32;
    let mut of = 0u32;
    let mut evidence: Vec<Evidence> = Vec::new();
    for (_, results) in per_package {
        let Some((_, state, found)) = results.iter().find(|(d, _, _)| d.id == def.id) else {
            continue;
        };
        match state {
            ItemState::NotApplicable => continue,
            ItemState::Present => with += 1,
            ItemState::Partial => partial += 1,
            ItemState::Missing => {}
        }
        of += 1;
        for e in found {
            if !evidence.contains(e) {
                evidence.push(e.clone());
            }
        }
    }
    evidence.sort();
    evidence.truncate(MAX_EVIDENCE);
    let state = if of == 0 {
        ItemState::NotApplicable
    } else if with == of {
        ItemState::Present
    } else if with + partial > 0 {
        ItemState::Partial
    } else {
        ItemState::Missing
    };
    ItemCard {
        item: def.id.to_string(),
        core: def.core,
        state,
        evidence,
        packages_with: (of > 0).then_some(with),
        packages_of: (of > 0).then_some(of),
        unsure: None,
    }
}

pub fn layer_state(items: &[ItemCard]) -> LayerState {
    let live = |c: &&ItemCard| c.state != ItemState::NotApplicable;
    let core: Vec<&ItemCard> = items.iter().filter(|c| c.core).filter(live).collect();
    let any_present = items.iter().any(|c| c.state == ItemState::Present);
    let any_partial = items.iter().any(|c| c.state == ItemState::Partial);
    if core.is_empty() {
        return if any_present {
            LayerState::Good
        } else if any_partial {
            LayerState::Partial
        } else {
            LayerState::Optional
        };
    }
    if core.iter().all(|c| c.state == ItemState::Present) {
        LayerState::Good
    } else if any_present || any_partial {
        LayerState::Partial
    } else {
        LayerState::None
    }
}

#[cfg(test)]
#[path = "limits_tests.rs"]
mod limits_tests;

#[cfg(test)]
#[path = "limits_review_tests.rs"]
mod limits_review_tests;

#[cfg(test)]
#[path = "limits_reading_tests.rs"]
mod limits_reading_tests;

#[cfg(test)]
#[path = "limits_points_tests.rs"]
mod limits_points_tests;

#[cfg(test)]
#[path = "yaml_tree_tests.rs"]
mod yaml_tree_tests;

#[cfg(test)]
#[path = "limits_tree_tests.rs"]
mod limits_tree_tests;

#[cfg(test)]
#[path = "limits_projects_tests.rs"]
mod limits_projects_tests;

#[cfg(test)]
#[path = "limits_last_tests.rs"]
mod limits_last_tests;

#[cfg(test)]
#[path = "linters_tests.rs"]
mod linters_tests;

#[cfg(test)]
#[path = "linters_proof_tests.rs"]
mod linters_proof_tests;

#[cfg(test)]
#[path = "linters_doubt_tests.rs"]
mod linters_doubt_tests;

#[cfg(test)]
#[path = "crafted_tests.rs"]
mod crafted_tests;

#[cfg(test)]
#[path = "checks_tests.rs"]
mod checks_tests;

#[cfg(test)]
#[path = "c_stack_tests.rs"]
mod c_stack_tests;

#[cfg(test)]
#[path = "golden_tests.rs"]
mod golden_tests;

#[cfg(test)]
#[path = "review_tests.rs"]
mod review_tests;

#[cfg(test)]
#[path = "features_tests.rs"]
mod features_tests;

#[cfg(test)]
#[path = "features_draft_tests.rs"]
mod features_draft_tests;

#[cfg(test)]
#[path = "reviewer_tests.rs"]
mod reviewer_tests;

#[cfg(test)]
#[path = "draft_tests.rs"]
mod draft_tests;

#[cfg(test)]
#[path = "draft_real_tests.rs"]
mod draft_real_tests;
