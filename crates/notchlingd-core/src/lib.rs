#![allow(
    clippy::result_large_err,
    clippy::new_without_default,
    clippy::len_without_is_empty
)]
#[path = "account/modules.rs"]
mod account_modules;
pub use account_modules::*;
#[path = "accounts/modules.rs"]
mod accounts_modules;
pub use accounts_modules::*;
pub mod acting;
#[path = "acting/modules.rs"]
mod acting_modules;
pub use acting_modules::*;
pub mod activity_ops;
#[path = "agent/modules.rs"]
mod agent_modules;
pub use agent_modules::*;
#[path = "agy/modules.rs"]
mod agy_modules;
pub use agy_modules::*;
#[path = "ask/modules.rs"]
mod ask_modules;
pub use ask_modules::*;
pub mod awake_loop;
#[path = "bots/modules.rs"]
mod bots_modules;
pub use bots_modules::*;
#[path = "bridge/modules.rs"]
mod bridge_modules;
pub use bridge_modules::*;
pub mod caller_session;
pub mod catalog_ops;
#[path = "checks/modules.rs"]
mod checks_modules;
pub use checks_modules::*;
pub mod chrome_ops;
pub mod cited;
#[path = "cluster/modules.rs"]
mod cluster_modules;
pub use cluster_modules::*;
#[path = "codex/modules.rs"]
mod codex_modules;
pub use codex_modules::*;
pub mod commands;
#[path = "commands/modules.rs"]
mod commands_modules;
pub use commands_modules::*;
#[path = "consent/modules.rs"]
mod consent_modules;
pub use consent_modules::*;
pub mod contract;
#[path = "control/modules.rs"]
mod control_modules;
pub use control_modules::*;
#[path = "cost/modules.rs"]
mod cost_modules;
pub use cost_modules::*;
#[path = "delegate/modules.rs"]
mod delegate_modules;
pub use delegate_modules::*;
pub mod disk;
#[path = "embed/modules.rs"]
mod embed_modules;
pub use embed_modules::*;
pub mod every_session;
#[path = "git/modules.rs"]
mod git_modules;
pub use git_modules::*;
#[path = "grant/modules.rs"]
mod grant_modules;
pub use grant_modules::*;
pub mod hook;
#[path = "hook/modules.rs"]
mod hook_modules;
pub use hook_modules::*;
pub mod identity;
#[path = "inbox/modules.rs"]
mod inbox_modules;
pub use inbox_modules::*;
#[path = "install/modules.rs"]
mod install_modules;
pub use install_modules::*;
#[path = "job/modules.rs"]
mod job_modules;
pub use job_modules::*;
pub mod jobs_cli;
pub mod late_emit;
pub mod late_reply;
pub mod late_room;
pub mod launch_spawn;
pub mod layout;
#[path = "limits/modules.rs"]
mod limits_modules;
pub use limits_modules::*;
pub mod machines_cli;
pub mod op_group;
pub mod op_kinds;
pub mod organizations_ops;
#[path = "outbox/modules.rs"]
mod outbox_modules;
pub use outbox_modules::*;
#[path = "pages/modules.rs"]
mod pages_modules;
pub use pages_modules::*;
pub mod presence;
pub mod process_facts;
pub mod prompts;
#[path = "providers/modules.rs"]
mod providers_modules;
pub use providers_modules::*;
pub mod quiet_ops;
#[path = "reads/modules.rs"]
mod reads_modules;
pub use reads_modules::*;
pub mod refresh_words;
#[path = "reload/modules.rs"]
mod reload_modules;
pub use reload_modules::*;
#[path = "reply/modules.rs"]
mod reply_modules;
pub use reply_modules::*;
pub mod screen_keep;
#[path = "search/modules.rs"]
mod search_modules;
pub use search_modules::*;
#[path = "session/modules.rs"]
mod session_modules;
pub use session_modules::*;
#[path = "settings/modules.rs"]
mod settings_modules;
pub use settings_modules::*;
pub mod setup_cards;
pub mod shell_jobs;
#[path = "skill/modules.rs"]
mod skill_modules;
pub use skill_modules::*;
#[path = "skills/modules.rs"]
mod skills_modules;
pub use skills_modules::*;
#[path = "snap/modules.rs"]
mod snap_modules;
pub use snap_modules::*;
pub mod switches;
pub mod turn_gate;
pub mod typing_locks;
#[path = "vault/modules.rs"]
mod vault_modules;
pub use vault_modules::*;
#[cfg(test)]
mod activity_mine_tests;
#[cfg(test)]
mod activity_ops_tests;
#[cfg(test)]
mod caller_delegate_review_tests;
#[cfg(test)]
mod caller_delegate_tests;
#[cfg(test)]
mod caller_session_tests;
#[cfg(test)]
mod caller_session_trailing_tests;
#[cfg(test)]
mod caller_trusted_tests;
#[cfg(any(test, feature = "testkit"))]
#[cfg_attr(
    not(test),
    allow(dead_code, unused_imports, unused_macros, unused_variables)
)]
pub mod catalog_ops_tests;
#[cfg(test)]
mod catalog_roles_tests;
#[cfg(test)]
mod chrome_ops_tests;
#[cfg(any(test, feature = "testkit"))]
#[cfg_attr(
    not(test),
    allow(dead_code, unused_imports, unused_macros, unused_variables)
)]
pub mod event_assert;
pub mod left_turns;
pub mod network_turns;
#[cfg(test)]
mod organizations_ops_tests;
#[cfg(all(test, any(target_os = "macos", target_os = "linux")))]
mod process_facts_tests;
#[cfg(test)]
mod prompts_mine_tests;
pub mod restart_turns;
#[cfg(any(test, feature = "testkit"))]
#[cfg_attr(
    not(test),
    allow(dead_code, unused_imports, unused_macros, unused_variables)
)]
pub mod setup_testkit;
#[cfg(any(test, feature = "testkit"))]
#[cfg_attr(
    not(test),
    allow(dead_code, unused_imports, unused_macros, unused_variables)
)]
pub mod test_tmp;
pub mod turn_failures;
pub mod wake_loop;
pub mod watch_cli;
#[cfg(test)]
mod watch_cli_tests;
