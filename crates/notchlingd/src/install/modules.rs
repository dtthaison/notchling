#[path = "asks.rs"]
pub mod install_asks;
#[path = "cli.rs"]
pub mod install_cli;
#[cfg(test)]
#[path = "ops_cluster_tests.rs"]
pub(crate) mod install_ops_cluster_tests;
