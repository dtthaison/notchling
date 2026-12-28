pub mod agent;
pub mod blocker;
mod claude_past;
pub mod command_job;
pub mod continue_on;
pub mod exited_store;
pub mod fresh;
pub mod history;
pub use notchling_term::iso;
pub mod job_fan;
pub mod jobs;
pub mod lanes;
mod later;
pub mod monitor;
pub mod names;
pub mod on_disk;
pub mod own_runs;
pub mod task_output;

#[cfg(test)]
mod blocker_tests;

#[cfg(test)]
mod jobs_prompt_tests;
#[cfg(test)]
mod jobs_tests;
#[cfg(test)]
mod monitor_continued_tests;
#[cfg(test)]
mod monitor_exited_tests;
#[cfg(test)]
mod monitor_tests;
#[cfg(any(test, feature = "testkit"))]
pub use notchling_core::testutil;

pub use agent::{Agent, AgentGroup, AgentTarget, NodeRef};
pub use blocker::{Blocker, BlockerKind};
pub use exited_store::ExitedStore;
pub use jobs::{config_dir_for_job, job_dirs, launch_flags, resume_arguments};
pub use lanes::{config_dirs, lane_at_path, read_lanes, ConfigDir, Lane, Roots};
pub use monitor::{Monitor, Probes};
pub use on_disk::{agents_on_disk, lane_jobs, live_jobs, same_session, terminal_runs, LaneJob};

pub fn list(roots: &Roots, probes: &Probes, now_ms: i64) -> Vec<Agent> {
    Monitor::default().poll(roots, probes, now_ms)
}
