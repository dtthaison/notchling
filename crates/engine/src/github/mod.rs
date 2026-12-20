pub mod api;
pub mod app_jwt;
pub mod app_read;
pub mod cli;
pub mod codes;
pub mod fake;
pub mod http;
pub mod installs;
pub mod issues;
pub mod manifest;
pub mod model;
pub mod needs;
pub mod poll;
pub mod rate;
pub mod repos;
pub mod scrub;
pub mod types;
pub mod watch;
mod wire;
pub mod write;
pub mod write_fake;

pub use api::{Api, GitHub};
pub use app_read::{AppRead, AppReadTransport, NoTokens, ReadTokens};
pub use cli::{GhCli, GhTransport, GH_NOT_FOUND, GH_SIGNED_OUT};
pub use fake::{FakeGitHub, FakeTransport, DIFF_ROUTE};
pub use http::{GraphQl, Request, Response, Transport, ISSUE_EDITS_QUERY};
pub use model::{
    Branch, CheckSummary, Diff, EditHistory, Issue, Pull, PullFile, TimelineEvent, TimelinePage,
};
pub use poll::PollState;
pub use rate::{Backoff, RateLimit};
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
mod tests_http;
#[cfg(test)]
mod tests_issues;
#[cfg(test)]
mod tests_poll;
#[cfg(test)]
mod tests_rate;
#[cfg(test)]
mod tests_scrub;
#[cfg(test)]
mod tests_types;
#[cfg(test)]
mod tests_watch;
