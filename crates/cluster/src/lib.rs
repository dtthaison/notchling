#![cfg_attr(not(test), forbid(unsafe_code))]
#![cfg_attr(not(test), deny(clippy::unwrap_used, clippy::expect_used))]

pub mod ack_book;
pub mod adapters;
pub mod agent_job;
pub mod blob;
pub mod claims;
pub mod core;
pub mod failover;
pub mod fence;
pub mod fence_gates;
pub mod grant_files;
pub mod grants;
pub mod held;
pub mod id;
pub mod invite;
pub mod jobs;
pub mod join;
pub mod login_files;
pub mod main_sessions;
pub mod members;
pub mod move_home;
pub mod outward;
pub mod persist;
pub mod policy;
pub mod promote;
pub mod ready;
pub mod restore;
pub mod returns;
pub mod shell_job;
pub mod snapshot;
pub mod standby_store;
pub mod state;
pub mod versions;
pub mod wire;
pub mod worker_switch;
pub mod workspace;

#[cfg(test)]
pub mod sim;
#[cfg(test)]
pub mod testkit;

pub use core::{Effect, Input, LocalCmd, NodeCore};
pub use id::{fingerprint, qualify, tool_of, NodeId, Qualified, Role, Tool};
pub use jobs::{Job, JobSpec, JobState};
pub use members::{Desired, Member, MemberState, Term};
pub use state::{role_of, ClusterState, Command, JournalEntry};
pub use versions::{compat, Compat, Purpose, Versions};

#[cfg(test)]
mod adapters_tests;
#[cfg(test)]
mod blob_tests;
#[cfg(test)]
mod claims_tests;
#[cfg(test)]
mod failover_lease_tests;
#[cfg(test)]
mod failover_tests;
#[cfg(test)]
mod fence_gates_tests;
#[cfg(test)]
mod fence_tests;
#[cfg(test)]
mod grant_files_hostile_tests;
#[cfg(test)]
mod grant_files_tests;
#[cfg(test)]
mod grants_env_tests;
#[cfg(test)]
mod grants_tests;
#[cfg(test)]
mod held_tests;
#[cfg(test)]
mod id_tests;
#[cfg(test)]
mod invite_tests;
#[cfg(test)]
mod jobs_tests;
#[cfg(test)]
mod join_tests;
#[cfg(test)]
mod logins_dispatch_tests;
#[cfg(test)]
mod main_sessions_tests;
#[cfg(test)]
mod move_home_tests;
#[cfg(test)]
mod move_home_unfenced_tests;
#[cfg(test)]
mod outward_tests;
#[cfg(test)]
mod policy_inbox_tests;
#[cfg(test)]
mod policy_invite_tests;
#[cfg(test)]
mod policy_promote_tests;
#[cfg(test)]
mod policy_secrets_tests;
#[cfg(test)]
mod policy_tests;
#[cfg(test)]
mod promote_tests;
#[cfg(test)]
mod ready_tests;
#[cfg(test)]
mod restore_tests;
#[cfg(test)]
mod returns_tests;
#[cfg(test)]
mod shell_job_tests;
#[cfg(test)]
mod standby_store_tests;
#[cfg(test)]
mod state_tests;
#[cfg(test)]
mod versions_own_tests;
#[cfg(test)]
mod versions_tests;
#[cfg(test)]
mod wire_tests;
#[cfg(test)]
mod workspace_tests;
