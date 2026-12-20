use std::path::{Path, PathBuf};
use std::sync::Arc;

use std::time::Duration;

use notchling_engine::bots::outputs::OutputStore;
use notchling_engine::bots::replay::valid_name;
use notchling_engine::bots::BotStore;

use crate::bots_build::BuildParts;
use crate::bots_replay::{NoPorts, ReplayHost, ReplayPorts};
use crate::bots_replay_case::Bind;

pub type ReplayBuilder =
    Arc<dyn Fn(&Arc<BotStore>, &Arc<OutputStore>) -> Arc<BuildParts> + Send + Sync>;

const CASE_LIMIT: Duration = Duration::from_secs(90 * 60);

pub fn trees_root(data: &Path) -> PathBuf {
    data.join("bots").join("replays").join("work").join("trees")
}

pub const SET_DIR: &str = "tools/bots/replay";
const SET_MAX_BYTES: u64 = 256 * 1024;

pub struct FileHost {
    store: Arc<BotStore>,
    data_dir: PathBuf,
    builder: Option<ReplayBuilder>,
}

impl FileHost {
    pub fn new(store: Arc<BotStore>, data_dir: PathBuf) -> FileHost {
        FileHost {
            store,
            data_dir,
            builder: None,
        }
    }

    pub fn with_builder(mut self, builder: Option<ReplayBuilder>) -> FileHost {
        self.builder = builder;
        self
    }

    fn roots(&self) -> Vec<PathBuf> {
        let mut roots = Vec::new();
        let Ok(instances) = self.store.list_instances(None, None) else {
            return roots;
        };
        for instance in instances {
            let Ok(Some(repo)) = self.store.project_repo(&instance.project) else {
                continue;
            };
            let root = PathBuf::from(repo.root);
            if !roots.contains(&root) {
                roots.push(root);
            }
        }
        roots
    }
}

fn read_set(dir: PathBuf, name: &str) -> Option<String> {
    let path = dir.join(format!("{name}.json"));
    let meta = std::fs::metadata(&path).ok()?;
    if !meta.is_file() || meta.len() > SET_MAX_BYTES {
        return None;
    }
    std::fs::read_to_string(path).ok()
}

impl ReplayHost for FileHost {
    fn set_text(&self, name: &str) -> Option<String> {
        if !valid_name(name) {
            return None;
        }
        read_set(self.data_dir.join("bots").join("replay"), name).or_else(|| {
            self.roots()
                .into_iter()
                .find_map(|root| read_set(root.join(SET_DIR), name))
        })
    }

    fn ports(&self, project: &str) -> Result<ReplayPorts, NoPorts> {
        let builder = self.builder.as_ref().ok_or(NoPorts::Builder)?;
        let root = self
            .store
            .project_repo(project)
            .ok()
            .flatten()
            .map(|repo| PathBuf::from(repo.root))
            .ok_or(NoPorts::Project)?;
        let outputs = Arc::new(OutputStore::new(&self.data_dir));
        let parts = builder(&self.store, &outputs);
        let rebuild = builder.clone();
        let bind: Bind = Arc::new(move |store, outputs| {
            let parts = rebuild(store, outputs);
            (parts.write.clone(), parts.review.clone())
        });
        Ok(ReplayPorts {
            write: parts.write.clone(),
            checks: parts.checks.clone(),
            review: parts.review.clone(),
            budget: parts.budget.clone(),
            diffs: parts.diffs.clone(),
            picks: parts.picks.clone(),
            clones: parts.clones.clone(),
            root,
            case_limit: CASE_LIMIT,
            bind: Some(bind),
            trees: Some(trees_root(&self.data_dir)),
        })
    }
}
