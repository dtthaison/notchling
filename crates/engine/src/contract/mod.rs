pub mod accounts;
pub mod antigravity;
pub mod baseline;
pub mod caller;
mod capability;
pub mod channel;
pub mod channel_draft;
pub mod channel_remote;
pub mod channels;
pub mod chrome;
pub mod claude;
pub mod codex;
pub mod commands;
pub mod conformance;
mod conformance_commands;
mod conformance_delegate;
mod conformance_held;
mod conformance_notchling;
mod conformance_notchling_drive;
mod conformance_notchling_options;
mod conformance_session_actions;
mod conformance_session_start;
mod conformance_subagents;
mod conformance_surfaces;
mod conformance_visualize;
pub mod flows;
pub mod matrix;
pub mod notchling;
mod provider;
mod registry;
mod send_back;
mod session_action;
pub mod session_start;
pub mod subagents;
mod support;
pub mod transcripts;

pub use capability::{Capability, Group};
pub use notchling_transcript::tool::Tool;
pub use provider::{Provider, Removal};
pub use registry::{Cell, Registry};
pub use send_back::{EarlierCopy, WhenSending};
pub use session_action::{SessionAction, ToolCommands};
pub use support::{Flow, Kind, Support, Unsupported};

#[cfg(test)]
#[path = "caller_tests.rs"]
mod caller_tests;
#[cfg(test)]
#[path = "registry_subagents_tests.rs"]
mod registry_subagents_tests;
#[cfg(test)]
#[path = "registry_tests.rs"]
mod registry_tests;
#[cfg(test)]
#[path = "support_tests.rs"]
mod support_tests;
#[cfg(test)]
#[path = "tool_tests.rs"]
mod tool_tests;

#[cfg(test)]
mod slash_issue_558_tests;
