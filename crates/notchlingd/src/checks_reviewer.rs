use crate::checks_ops::ChecksOps;
use notchling_engine::bots::model::Level;
use notchling_engine::bots::BotStore;
use notchling_engine::checks::reviewer::Inputs;
use std::path::Path;
use std::sync::Arc;

pub type ReviewerLevel = Arc<dyn Fn(&Path) -> Option<Level> + Send + Sync>;

pub fn reviewer_level(store: &BotStore, folder: &Path) -> Option<Level> {
    let folder = folder.display().to_string();
    store
        .list_instances(None, None)
        .ok()?
        .into_iter()
        .filter(|i| i.bot == crate::bots_review::BOT && i.level != Level::Off)
        .find(|i| {
            i.project == folder
                || root_of(store, &i.project).is_some_and(|root| same_folder(&root, &folder))
        })
        .map(|i| i.level)
}

pub fn from_store(store: Arc<BotStore>) -> ReviewerLevel {
    Arc::new(move |folder: &Path| reviewer_level(&store, folder))
}

fn root_of(store: &BotStore, project: &str) -> Option<String> {
    store
        .project_repo(project)
        .ok()
        .flatten()
        .map(|p| p.root)
        .filter(|root| !root.is_empty())
}

fn same_folder(root: &str, folder: &str) -> bool {
    let root = std::fs::canonicalize(root)
        .map(|p| p.display().to_string())
        .unwrap_or_else(|_| root.trim_end_matches('/').to_string());
    root == folder.trim_end_matches('/')
}

impl ChecksOps {
    pub fn link_reviewer(&self, level: ReviewerLevel) {
        let _ = self.reviewer.set(level);
    }

    pub(crate) fn scan_inputs(&self, root: &Path) -> Inputs {
        Inputs {
            reviewer_bot: self.reviewer.get().and_then(|level| level(root)),
        }
    }
}

#[cfg(test)]
#[path = "checks_reviewer_tests.rs"]
mod checks_reviewer_tests;
