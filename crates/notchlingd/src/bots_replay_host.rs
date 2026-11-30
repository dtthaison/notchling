use std::path::PathBuf;
use std::sync::Arc;

use notchling_engine::bots::replay::valid_name;
use notchling_engine::bots::BotStore;

use crate::bots_replay::{ReplayHost, ReplayPorts};

pub const SET_DIR: &str = "tools/bots/replay";
const SET_MAX_BYTES: u64 = 256 * 1024;

pub struct FileHost {
    store: Arc<BotStore>,
    data_dir: PathBuf,
}

impl FileHost {
    pub fn new(store: Arc<BotStore>, data_dir: PathBuf) -> FileHost {
        FileHost { store, data_dir }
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

    fn ports(&self) -> Option<ReplayPorts> {
        None
    }
}
