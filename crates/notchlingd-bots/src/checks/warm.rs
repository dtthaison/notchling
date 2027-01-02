use crate::checks_gate::project_of;
use crate::checks_ops::ChecksOps;
use crate::checks_projects::project_root;
use notchling_engine::sessions::Agent;
use notchling_work::checks::turn_end::TurnTool;
use notchling_work::checks::warm::{classify, stale, Event, Found, Seen, WarmWatch};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, UNIX_EPOCH};

pub const CANCEL_WAIT: Duration = Duration::from_secs(5);
pub const MAX_TREES: usize = 512;

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

pub fn seen_of(agents: &[Agent]) -> Vec<Seen> {
    agents
        .iter()
        .filter(|a| a.node.is_none() && !a.cwd.is_empty())
        .filter_map(|a| {
            let tool = TurnTool::of(&a.id);
            if tool == Some(TurnTool::Antigravity) {
                return Some(Seen {
                    row: a.id.clone(),
                    cwd: a.cwd.clone(),
                    size: 0,
                    modified_ms: a.since_ms,
                });
            }
            let meta = std::fs::metadata(a.transcript_path.as_deref()?).ok()?;
            let modified_ms = meta
                .modified()
                .ok()
                .and_then(|m| m.duration_since(UNIX_EPOCH).ok())
                .map_or(0, |d| d.as_millis() as i64);
            Some(Seen {
                row: if tool.is_some() {
                    a.id.clone()
                } else {
                    a.session_id()?
                },
                cwd: a.cwd.clone(),
                size: meta.len(),
                modified_ms,
            })
        })
        .collect()
}

impl ChecksOps {
    fn any_warm(&self) -> bool {
        self.gate
            .settings
            .as_ref()
            .is_some_and(|s| s.all().values().any(|g| g.on && g.warm))
    }

    pub(crate) fn warm_tick(
        &self,
        watch: &mut WarmWatch,
        agents: &dyn Fn() -> Vec<Agent>,
    ) -> Vec<String> {
        let acting = self.gate.link.get().is_some_and(|link| (link.acting)());
        if !acting || !self.any_warm() {
            *watch = WarmWatch::default();
            return Vec::new();
        }
        let mut seen = seen_of(&agents());
        {
            let book = lock(&self.gate.book);
            seen.retain(|s| !book.chain(&s.row).is_some_and(|c| c.paused));
        }
        let step = watch.step(&seen, (self.clock)());
        for cwd in &step.changed {
            self.warm_changed(cwd);
        }
        step.quiet
            .iter()
            .filter_map(|cwd| self.warm_start(cwd))
            .collect()
    }

    fn warm_target(&self, cwd: &str) -> Option<(String, PathBuf)> {
        let root = Some(Path::new(cwd))
            .filter(|p| p.is_absolute())
            .and_then(project_of)?;
        let project = project_root(&root).display().to_string();
        let gate = self.gate.settings.as_ref()?.get(&project);
        (gate.on && gate.warm).then_some((project, root))
    }

    fn tree_of(&self, root: &Path) -> Option<String> {
        self.gate
            .tree
            .get()
            .and_then(|tree| tree(root))
            .map(|t| t.key)
    }

    fn running_warm(&self, project: &str) -> Option<Option<String>> {
        let runs = lock(&self.gate.runs.by_project);
        runs.get(project)
            .filter(|r| r.warm && !r.finished())
            .map(|r| r.tree.clone())
    }

    fn warm_changed(&self, cwd: &str) {
        let Some((project, root)) = self.warm_target(cwd) else {
            return;
        };
        let at = root.display().to_string();
        let Some(running) = self.running_warm(&at) else {
            return;
        };
        let tree = self.tree_of(&root);
        if stale(running.as_deref(), tree.as_deref())
            && self.cancel_warm(&at, running.as_deref(), CANCEL_WAIT)
        {
            self.warm_note(&project, Event::Cancelled);
        }
    }

    fn warm_start(&self, cwd: &str) -> Option<String> {
        let (project, root) = self.warm_target(cwd)?;
        let tree = self.tree_of(&root)?;
        let at = root.display().to_string();
        if lock(&self.gate.warm_trees).get(&at) == Some(&tree) {
            return None;
        }
        if let Some(running) = self.running_warm(&at) {
            if running.as_deref() == Some(tree.as_str()) {
                return None;
            }
            if self.cancel_warm(&at, running.as_deref(), CANCEL_WAIT) {
                self.warm_note(&project, Event::Cancelled);
            }
        }
        {
            let mut runs = lock(&self.gate.runs.by_project);
            if let Some(r) = runs.get(&at) {
                if !r.finished() || (r.tree.as_deref() == Some(tree.as_str()) && !r.failed()) {
                    return None;
                }
                runs.remove(&at);
            }
            self.start_run(&mut runs, &at, Some(tree.clone()), true, None)?;
        }
        self.warm_seen(&at, Some(&tree));
        Some(project)
    }

    pub(crate) fn warm_seen(&self, project: &str, tree: Option<&str>) {
        let Some(tree) = tree else {
            return;
        };
        let mut trees = lock(&self.gate.warm_trees);
        if trees.len() >= MAX_TREES && !trees.contains_key(project) {
            trees.clear();
        }
        trees.insert(project.to_string(), tree.to_string());
    }

    pub(crate) fn warm_stop(&self, session: &str, at: &str, tree: Option<&str>) {
        let Some(now) = tree else {
            return;
        };
        let (found, stale_tree) = {
            let mut runs = lock(&self.gate.runs.by_project);
            if runs.get(at).is_some_and(|r| r.warm && r.failed()) {
                runs.remove(at);
            }
            match runs.get(at) {
                Some(r) => {
                    let finished = r.finished();
                    let found = Found {
                        warm: r.warm,
                        same_tree: r.tree.is_some() && r.tree.as_deref() == tree,
                        finished,
                    };
                    let stale_tree = (r.warm && !finished && stale(r.tree.as_deref(), tree))
                        .then(|| r.tree.clone());
                    (Some(found), stale_tree)
                }
                None => (None, None),
            }
        };
        let project = &project_root(Path::new(at)).display().to_string();
        if let Some(old) = stale_tree {
            if self.cancel_warm(at, old.as_deref(), Duration::ZERO) {
                self.warm_note(project, Event::Cancelled);
            }
        }
        if found.is_none() && lock(&self.gate.book).unchanged(session, now) {
            return;
        }
        self.warm_note(project, classify(found));
    }

    pub(crate) fn warm_note(&self, project: &str, event: Event) {
        if let Some(store) = self.gate.warm.as_ref() {
            let _ = store.record(project, event);
        }
    }

    pub(crate) fn with_warm(&self, mut row: Value) -> Value {
        let Some(project) = row["project"].as_str() else {
            return row;
        };
        let Some(stats) = self.gate.warm.as_ref().and_then(|s| s.stats(project)) else {
            return row;
        };
        let mut warm = json!(stats);
        if let Some(rate) = stats.hit_rate() {
            warm["hitRate"] = json!(rate);
        }
        row["warm"] = warm;
        row
    }
}

#[cfg(test)]
#[path = "warm_tests.rs"]
mod checks_warm_tests;
