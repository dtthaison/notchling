mod bound;
pub mod client;
mod conn;
pub mod descriptors;
pub mod fit;
pub mod footprint;
#[cfg(test)]
mod footprint_tests;
pub mod framing;
mod hub;
pub mod leftover;
pub mod lock;
mod outgoing;
mod own;
pub mod peer;
mod per_connection;
mod presence;
mod record;
pub mod restarts;
pub mod server;
pub mod spawn;
mod still_there;
pub mod tier;
mod trace;
pub mod transport;
mod unserved;
pub mod wire;

#[cfg(test)]
mod bound_tests;
#[cfg(test)]
mod presence_tests;
#[cfg(test)]
mod server_audit_reason_tests;
#[cfg(test)]
mod server_audit_tests;
#[cfg(test)]
mod server_draining_tests;
#[cfg(test)]
mod server_events_tests;
#[cfg(test)]
mod server_limits_tests;
#[cfg(test)]
mod server_long_list_tests;
#[cfg(test)]
mod server_may_call_tests;
#[cfg(test)]
mod server_scoped_tests;
#[cfg(test)]
mod server_slots_tests;
#[cfg(test)]
mod server_tier_events_tests;
#[cfg(test)]
mod still_there_tests;
#[cfg(test)]
mod wire_ops_tests;
#[cfg(test)]
mod wire_topics_tests;

#[cfg(test)]
mod agent_called_tests;
#[cfg(test)]
mod server_fd_tests;
#[cfg(test)]
mod server_lost_tests;
#[cfg(test)]
mod server_tests;
#[cfg(test)]
pub(crate) mod testutil;

pub use bound::{bind as bind_identity, bound_identity, Bound};
pub use client::{server_trusted, Client, ClientError, ConnectOptions, CALL_TIMEOUT};
pub use framing::{MAX_LINE, MAX_LONG_LINE};
pub use per_connection::{keep, kept, open as open_connection, OpenConnection};
pub use server::{
    on_descriptor_shortage, AgentCall, AgentIdentity, Caller, Handler, Limits, OpHome, OpSpec,
    Server, ServerConfig, ServerHandle,
};
pub use spawn::{
    ensure_daemon, ensure_daemon_after, ensure_daemon_with, spawn_allowed, SpawnOptions, Started,
    REPLACED_ENV,
};
pub use still_there::{caller_still_there, watch as watch_caller, Watched};
pub use tier::{Allowlist, APP_TIER_PATHS_ENV};
pub use wire::{
    ops, topics, ApiError, ClientKind, DaemonStatus, ErrorCode, Event, HelloReply, OpenConnections,
    OpenFiles, Tier, API_VERSION,
};

pub const SOCKET_NAME: &str = "notchlingd.sock";
pub const AUDIT_NAME: &str = "audit.jsonl";

pub fn pipe_name(user: &str) -> String {
    format!(r"\\.\pipe\notchlingd-{user}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_pipe_is_named_per_user() {
        assert_eq!(pipe_name("me"), r"\\.\pipe\notchlingd-me");
    }
}
