#[path = "cli.rs"]
pub mod release_cli;
#[path = "ops.rs"]
pub mod release_ops;

#[cfg(test)]
#[path = "ops_tests.rs"]
mod release_ops_tests;
