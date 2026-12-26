use notchling_engine::delegate::claude_jobs::{Pids, Seen};
use notchling_engine::sessions::fresh::Process;

pub struct RealPids;

pub(crate) const MAX_SCAN: usize = 16384;

impl Pids for RealPids {
    fn start_of(&self, pid: u32) -> Option<u64> {
        if pid == 0 || matches!(crate::process_facts::process(pid), Process::Gone) {
            return None;
        }
        crate::process_facts::start_time(pid)
    }

    fn process(&self, pid: u32) -> Process {
        crate::process_facts::process(pid)
    }

    fn group_alive(&self, pgid: u32) -> bool {
        crate::process_facts::group_alive(pgid)
    }

    fn parent_of(&self, pid: u32) -> Option<u32> {
        crate::process_facts::parent(pid)
    }

    fn scan(&self) -> Option<Vec<Seen>> {
        let me = std::process::id();
        let pids = crate::process_facts::own_pids(MAX_SCAN)?;
        Some(
            pids.into_iter()
                .filter(|pid| *pid != me)
                .filter_map(|pid| match crate::process_facts::env_of(pid) {
                    Some(env) => Some(Seen::from_env(pid, env)),
                    None => is_claude(pid).then(|| Seen::unreadable(pid)),
                })
                .filter(Seen::matters)
                .collect(),
        )
    }
}

pub(crate) fn named_claude(path: &str) -> bool {
    std::path::Path::new(path)
        .file_name()
        .is_some_and(|n| n == "claude")
}

fn is_claude(pid: u32) -> bool {
    crate::process_facts::argv(pid)
        .and_then(|argv| argv.into_iter().next())
        .is_some_and(|first| named_claude(&first))
        || crate::process_facts::exe(pid).is_some_and(|exe| named_claude(&exe.to_string_lossy()))
}

#[cfg(all(test, unix))]
#[path = "claude_pids_tests.rs"]
mod tests;
