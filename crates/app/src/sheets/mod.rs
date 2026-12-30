pub mod agents;
#[cfg(test)]
mod agents_tests;
#[cfg(target_os = "macos")]
pub mod agents_view;
pub mod banner;
pub mod capabilities;
#[cfg(test)]
mod capabilities_tests;
#[cfg(target_os = "macos")]
pub mod capabilities_view;
#[cfg(target_os = "macos")]
pub mod chrome_view;
pub mod client_check;
pub mod client_model;
#[cfg(test)]
mod client_model_check_tests;
#[cfg(test)]
mod client_model_tests;
#[cfg(target_os = "macos")]
pub mod client_view;
#[cfg(target_os = "macos")]
pub mod continue_view;
pub mod delegate_pool_rows;
#[cfg(target_os = "macos")]
pub mod delegate_pool_rows_view;
pub mod delegate_rows;
#[cfg(target_os = "macos")]
pub mod delegate_rows_view;
#[cfg(target_os = "macos")]
pub mod header;
#[cfg(test)]
mod header_tests;
pub mod hook_rows;
#[cfg(test)]
mod hook_rows_tests;
pub mod layout;
pub mod mcp_add;
#[cfg(target_os = "macos")]
pub mod mcp_add_view;
pub mod models_refresh;
pub mod models_rows;
#[cfg(test)]
mod models_rows_tests;
pub mod new_session;
pub mod new_session_agent;
#[cfg(target_os = "macos")]
pub mod new_session_agent_view;
#[cfg(test)]
mod new_session_chrome_tests;
#[cfg(test)]
mod new_session_codex_tests;
mod new_session_model;
#[cfg(test)]
mod new_session_run_on_tests;
#[cfg(test)]
mod new_session_service_tests;
#[cfg(test)]
mod new_session_surface_tests;
#[cfg(target_os = "macos")]
pub mod reload_view;
#[cfg(target_os = "macos")]
pub mod rename_view;
pub mod renders;
pub mod run_on;
pub mod run_on_source;
#[cfg(target_os = "macos")]
pub mod run_on_view;
pub mod search_rows;
#[cfg(target_os = "macos")]
pub mod search_rows_view;
#[cfg(target_os = "macos")]
pub mod second_opinion_view;
pub mod semantic;
#[cfg(target_os = "macos")]
pub mod semantic_view;
pub mod settings;
pub mod settings_agent;
pub mod settings_agent_mcp;
pub mod settings_attention;
pub mod settings_cluster;
#[cfg(test)]
mod settings_cluster_tests;
pub mod settings_codex;
pub mod settings_disk;
#[cfg(test)]
mod settings_disk_tests;
pub mod settings_frame;
pub mod settings_github;
#[cfg(target_os = "macos")]
pub mod settings_hooks_view;
pub mod settings_pages;
pub mod settings_semantic;
#[cfg(target_os = "macos")]
pub mod settings_skills_view;
#[cfg(test)]
mod settings_tabs_tests;
#[cfg(target_os = "macos")]
pub mod settings_view;
#[cfg(test)]
mod settings_words_tests;
pub mod sidecar_rows;
pub mod skills_models;
#[cfg(test)]
mod skills_models_tests;
pub mod skills_rows;
#[cfg(test)]
mod skills_rows_tests;
#[cfg(target_os = "macos")]
pub mod view;
#[cfg(all(test, target_os = "macos"))]
mod view_busy_tests;
pub mod whats_new;
#[cfg(test)]
mod whats_new_tests;
#[cfg(target_os = "macos")]
pub mod whats_new_view;
