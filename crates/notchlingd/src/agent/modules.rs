#[cfg(test)]
#[path = "classes_tests.rs"]
pub(crate) mod agent_classes_tests;
#[path = "cli.rs"]
pub mod agent_cli;
#[path = "endpoint_asks.rs"]
pub mod agent_endpoint_asks;
#[path = "endpoint_cli.rs"]
pub mod agent_endpoint_cli;
#[path = "endpoints.rs"]
pub mod agent_endpoints;
#[path = "mcp_cli.rs"]
pub mod agent_mcp_cli;
#[path = "mcp_ops.rs"]
pub mod agent_mcp_ops;
#[path = "review_ops.rs"]
pub mod agent_review_ops;
#[path = "skills.rs"]
pub mod agent_skills;
#[cfg(test)]
#[path = "skills_tests.rs"]
pub(crate) mod agent_skills_tests;
#[path = "with_key.rs"]
pub mod agent_with_key;
