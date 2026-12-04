use notchling_engine::delegate::claude_jobs::Pids;
use notchling_engine::sessions::fresh::Process;

pub(crate) struct RealPids;

impl Pids for RealPids {
    fn start_of(&self, pid: u32) -> Option<u64> {
        if pid == 0 || matches!(crate::process_facts::process(pid), Process::Gone) {
            return None;
        }
        crate::process_facts::start_time(pid)
    }

    fn group_alive(&self, pgid: u32) -> bool {
        crate::process_facts::group_alive(pgid)
    }

    fn parent_of(&self, pid: u32) -> Option<u32> {
        crate::process_facts::parent(pid)
    }
}

#[cfg(all(test, unix))]
#[path = "delegate_claude_pids_tests.rs"]
mod tests;
