#![forbid(unsafe_code)]
#![cfg_attr(not(test), deny(clippy::unwrap_used, clippy::expect_used))]

pub mod acp;
pub mod ask_card;
mod auto_hard_ask;
pub mod auto_review;
pub mod auto_reviewer;
pub mod auto_reviewer_pick;
mod auto_shell;
pub mod catalog;
pub mod cli;
mod cli_run;
pub mod defaults;
pub mod display;
pub mod endpoint;
pub mod endpoint_open;
pub mod endpoints;
mod forge;
pub mod git_index;
mod inline_code;
mod instruction_imports;
pub mod instructions;
pub mod lease;
pub mod mcp;
pub mod model_options;
mod net_guard;
pub mod output;
pub mod permission;
pub mod pictures;
mod prompt_deadline;
mod prompt_files;
mod provenance;
pub mod provider;
pub mod relay;
pub mod repl;
mod rules;
pub mod run;
pub mod secrets;
mod shell_braces;
mod shell_changes;
mod shell_confined;
mod shell_denied;
#[cfg(all(test, unix))]
mod shell_denied_tests;
mod shell_dirs;
mod shell_git;
mod shell_hard;
#[cfg(all(test, unix))]
mod shell_hard_tests;
mod shell_known;
mod shell_literal;
#[cfg(all(test, unix))]
mod shell_look_tests;
mod shell_loose;
mod shell_lost;
mod shell_network;
mod shell_options;
mod shell_paths;
mod shell_plain;
mod shell_programs;
mod shell_reader;
mod shell_reads;
#[cfg(all(test, unix))]
mod shell_review_tests;
mod shell_sed;
mod shell_sight;
mod shell_split;
mod shell_trees;
mod shell_values;
mod shell_wraps;
mod shell_writes;
pub mod skills;
pub mod store;
pub mod tool_profile;
pub mod tools;
pub mod transcript;
pub mod trust;
pub mod words;

#[cfg(test)]
mod display_tests;
#[cfg(test)]
mod permission_join_tests;
#[cfg(test)]
mod permission_tests;
mod sandbox;
mod sandbox_paths;
mod sandbox_permissions;
mod sandbox_rules;
mod session_facts;
#[cfg(test)]
mod trust_tests;
