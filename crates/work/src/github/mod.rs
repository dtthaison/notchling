pub mod api;
pub mod app_jwt;
pub mod app_read;
pub mod cli;
pub use notchling_engine::github::codes;
pub mod fake;
pub mod gate;
pub mod http;
pub mod installs;
pub mod issues;
pub mod manifest;
pub mod model;
pub use notchling_engine::github::needs;
pub mod poll;
pub use notchling_engine::github::rate;
pub mod repos;
mod required;
pub mod scrub;
mod token_text;
pub use notchling_engine::github::types;
pub mod watch;
mod wire;
pub mod write;
pub mod write_fake;

pub use api::{Api, GitHub};
pub use app_read::{AppRead, AppReadTransport, NoTokens, ReadTokens};
pub use cli::{GhCli, GhTransport, GH_NOT_FOUND, GH_SIGNED_OUT};
pub use fake::{FakeGitHub, FakeTransport, DIFF_ROUTE, STATUS_ROUTE};
pub use http::{GraphQl, Request, Response, Transport, ISSUE_EDITS_QUERY};
pub use model::{
    Branch, CheckSummary, Diff, EditHistory, Issue, Pull, PullFile, RunState, TimelineEvent,
    TimelinePage, MAX_DIFF,
};
pub use poll::PollState;
pub use rate::{Backoff, RateLimit};
pub use required::{passes, Required};
pub use scrub::scrub;
pub use types::{Error, Etag, Page, Repo, Untrusted};
pub use wire::timestamp;

#[cfg(test)]
mod tests_api;
#[cfg(test)]
mod tests_app_read;
#[cfg(test)]
mod tests_cli;
#[cfg(test)]
mod tests_gate;
#[cfg(test)]
mod tests_http;
#[cfg(test)]
mod tests_issues;
#[cfg(test)]
mod tests_poll;
#[cfg(test)]
mod tests_required;
#[cfg(test)]
mod tests_review_diff;
#[cfg(test)]
mod tests_scrub;
#[cfg(test)]
mod tests_watch;
