use crate::attach::LiveLauncher;
use crate::bots_build_ports::Checks;
use crate::bots_build_wire::NoChecks;
use crate::bots_checks::{Bundler, ClusterFleet, GitBundler, NodeChecks};
use crate::bots_checks_here::{
    short_root, HereParts, MacChecks, MacRoom, MacSandbox, PlacedChecks,
};
use crate::bots_verify_repro::real::GitRun;
use crate::daemon_wiring::Wired;
use crate::layout::Layout;
use notchling_engine::bridge::net::crypto::sha256_hex;
use notchling_engine::control::launcher::claude_path;
use notchling_engine::control::RealLauncher;
use notchling_engine::machines::process::ProcessRunner;
use notchling_work::bots::outputs::OutputStore;
use notchling_work::bots::BotStore;
use notchling_work::checks::pids::Pids;
use std::path::{Path, PathBuf};
use std::sync::Arc;

#[derive(Clone)]
pub struct BuilderChecks {
    pub nodes: Option<Arc<NodeChecks>>,
    pub here: Arc<MacChecks>,
}

fn named_for(data_dir: &Path, what: &str) -> String {
    let own = sha256_hex(data_dir.to_string_lossy().as_bytes());
    format!("{what}-{}", &own[..12])
}

pub fn root_of(data_dir: &Path) -> PathBuf {
    notchling_platform::paths::cache_dir()
        .unwrap_or_else(|| std::env::temp_dir().join("notchling"))
        .join(named_for(data_dir, "checks"))
}

pub fn repro_scratch(data_dir: &Path) -> PathBuf {
    let temp = std::env::temp_dir();
    let verify = temp.canonicalize().unwrap_or(temp).join("notchling-verify");
    verify.join(named_for(data_dir, "scratch"))
}

pub fn repro_run(data_dir: &Path, fence: Vec<PathBuf>, pids: Pids) -> Arc<GitRun> {
    let scratch = repro_scratch(data_dir);
    Arc::new(GitRun::new(Arc::new(ProcessRunner), scratch, fence, pids))
}

impl BuilderChecks {
    pub fn new(
        store: &Arc<BotStore>,
        outputs: &Arc<OutputStore>,
        wired: &Wired,
        layout: &Layout,
    ) -> BuilderChecks {
        let home = notchling_platform::paths::home().unwrap_or_else(|| layout.home());
        let bots = layout.data_dir.join("bots");
        let bundler: Arc<dyn Bundler> = Arc::new(GitBundler::new(
            Arc::new(LiveLauncher::new(RealLauncher::with_claude(claude_path(
                &home,
            )))),
            bots.join("check-bundle-work"),
        ));
        let nodes = wired.cluster.node.as_ref().ok().map(|node| {
            Arc::new(NodeChecks::new(
                store.clone(),
                Arc::new(ClusterFleet::new(
                    node.clone(),
                    wired.cluster.check_peers.clone(),
                    notchling_engine::machines::registry::RegistryFiles::single(&layout.data_dir),
                )),
                outputs.clone(),
                bundler.clone(),
                bots.join("check-bundles"),
                Arc::new(crate::acting_ops::now_ms),
            ))
        });
        let root = root_of(&layout.data_dir);
        let here = MacChecks::new(HereParts {
            store: store.clone(),
            outputs: outputs.clone(),
            bundler,
            sandbox: Arc::new(MacSandbox::new(
                home.clone(),
                layout.data_dir.clone(),
                root.clone(),
                wired.programs.get().cloned().unwrap_or_default(),
            )),
            room: Arc::new(MacRoom),
            root,
            short: short_root(),
            home,
            now: Arc::new(crate::acting_ops::now_ms),
        });
        BuilderChecks { nodes, here }
    }

    pub fn placed(&self) -> Arc<dyn Checks> {
        let machines: Arc<dyn Checks> = match &self.nodes {
            Some(nodes) => nodes.clone(),
            None => Arc::new(NoChecks),
        };
        Arc::new(PlacedChecks::new(machines, self.here.clone()))
    }
}

#[cfg(all(test, target_os = "macos"))]
#[path = "wiring_repro_tests.rs"]
mod repro_tests;

#[cfg(test)]
mod tests {
    use super::{repro_scratch, root_of};
    use std::path::Path;

    #[test]
    fn two_daemons_never_share_a_folder_and_it_is_outside_their_data() {
        let (one, two) = (Path::new("data-one"), Path::new("data-two"));
        assert_ne!(root_of(one), root_of(two));
        assert_eq!(root_of(one), root_of(one));
        assert!(!root_of(one).starts_with(one));
        let own = notchling_platform::paths::cache_dir().unwrap();
        assert_eq!(root_of(one).parent(), Some(own.as_path()));
        assert_ne!(repro_scratch(one), repro_scratch(two));
        assert_eq!(repro_scratch(one), repro_scratch(one));
    }
}
