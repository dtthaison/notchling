#[cfg(test)]
#[path = "tests.rs"]
pub(crate) mod daemon_tests;
#[path = "wiring.rs"]
pub mod daemon_wiring;
#[path = "wiring_bots.rs"]
pub mod daemon_wiring_bots;
#[path = "wiring_checks.rs"]
pub(crate) mod daemon_wiring_checks;
#[cfg(test)]
#[path = "wiring_codex_tests.rs"]
pub(crate) mod daemon_wiring_codex_tests;
#[path = "wiring_embed.rs"]
pub(crate) mod daemon_wiring_embed;
#[cfg(test)]
#[path = "wiring_embed_tests.rs"]
pub(crate) mod daemon_wiring_embed_tests;
#[path = "wiring_endpoints.rs"]
pub mod daemon_wiring_endpoints;
#[path = "wiring_install.rs"]
pub mod daemon_wiring_install;
#[path = "wiring_machines.rs"]
pub mod daemon_wiring_machines;
#[path = "wiring_phase8.rs"]
pub mod daemon_wiring_phase8;
#[path = "wiring_release.rs"]
pub(crate) mod daemon_wiring_release;
#[path = "wiring_search.rs"]
pub(crate) mod daemon_wiring_search;
#[path = "wiring_setup.rs"]
pub(crate) mod daemon_wiring_setup;
#[path = "wiring_updates.rs"]
pub mod daemon_wiring_updates;
