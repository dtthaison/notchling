#[path = "fetch.rs"]
pub mod embed_fetch;
#[path = "jobs.rs"]
pub mod embed_jobs;
#[cfg(test)]
#[path = "jobs_tests.rs"]
pub(crate) mod embed_jobs_tests;
#[path = "ops.rs"]
pub mod embed_ops;
#[path = "paths.rs"]
pub mod embed_paths;
#[path = "scope.rs"]
pub mod embed_scope;
