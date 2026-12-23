#![allow(clippy::result_large_err)]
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
pub mod attach;
pub mod autonomy_ops;
pub mod awake_loop;
pub mod awake_ops;
#[path = "bots/modules.rs"]
mod bots_modules;
pub use bots_modules::*;
#[path = "bridge/modules.rs"]
mod bridge_modules;
pub use bridge_modules::*;
pub mod caller_session;
pub mod capabilities_ops;
pub mod catalog_ops;
pub mod chat_cli;
pub mod chat_ops;
#[path = "checks/modules.rs"]
mod checks_modules;
pub use checks_modules::*;
pub mod chrome_ops;
pub mod cited;
pub mod claude_mcp_cli;
pub mod claude_mcp_ops;
pub mod cli;
pub mod clients;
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
#[cfg(test)]
#[path = "commands/tests.rs"]
mod commands_tests;
pub mod daemon;
#[path = "daemon/modules.rs"]
mod daemon_modules;
#[cfg(test)]
#[path = "daemon/routes_tests.rs"]
mod daemon_routes_tests;
#[cfg(test)]
#[path = "op_kinds_tests.rs"]
mod op_kinds_tests;
pub use daemon_modules::*;
#[path = "delegate/modules.rs"]
mod delegate_modules;
pub use delegate_modules::*;
#[path = "delivery/modules.rs"]
mod delivery_modules;
pub use delivery_modules::*;
#[path = "release/modules.rs"]
mod release_modules;
pub use release_modules::*;
pub mod diagnostics;
pub mod disk;
#[path = "embed/modules.rs"]
mod embed_modules;
pub use embed_modules::*;
pub mod every_session;
pub mod file_asks;
pub mod file_cli;
#[path = "git/modules.rs"]
mod git_modules;
pub use git_modules::*;
#[path = "github/modules.rs"]
mod github_modules;
pub use github_modules::*;
#[path = "grant/modules.rs"]
mod grant_modules;
pub use grant_modules::*;
pub mod help_cli;
pub mod hook;
#[path = "hook/modules.rs"]
mod hook_modules;
pub use hook_modules::*;
pub mod host_id;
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
#[path = "log/modules.rs"]
mod log_modules;
pub use log_modules::*;
pub mod machines_cli;
pub mod mine_cli;
pub mod model_asks;
pub mod models_cli;
pub mod models_ops;
pub mod network_cli;
pub mod not_built;
pub mod op_group;
pub mod op_kinds;
pub mod organizations_ops;
#[path = "outbox/modules.rs"]
mod outbox_modules;
pub use outbox_modules::*;
#[path = "outputs/modules.rs"]
mod outputs_modules;
pub use outputs_modules::*;
#[path = "pages/modules.rs"]
mod pages_modules;
pub use pages_modules::*;
pub mod phase8_cli;
pub mod postmen_wiring;
mod presence;
mod process_facts;
pub mod project_cli;
pub mod prompts;
#[path = "providers/modules.rs"]
mod providers_modules;
pub use providers_modules::*;
pub mod quiet_ops;
#[path = "reads/modules.rs"]
mod reads_modules;
pub use reads_modules::*;
mod refresh_words;
#[path = "reload/modules.rs"]
mod reload_modules;
pub use reload_modules::*;
#[path = "reply/modules.rs"]
mod reply_modules;
use reply_modules::*;
mod screen_keep;
#[path = "search/modules.rs"]
mod search_modules;
pub use search_modules::*;
pub mod semantic_cli;
pub mod service;
pub(crate) use service::current_uid;
#[path = "session/modules.rs"]
mod session_modules;
pub use session_modules::*;
mod sessions_args;
#[path = "settings/modules.rs"]
mod settings_modules;
pub use settings_modules::*;
pub mod setup_cards;
pub mod shell_jobs;
#[path = "shells/modules.rs"]
mod shells_modules;
pub use shells_modules::*;
pub mod signals;
#[path = "skill/modules.rs"]
mod skill_modules;
pub use skill_modules::*;
#[path = "skills/modules.rs"]
mod skills_modules;
pub use skills_modules::*;
#[cfg(test)]
pub(crate) mod slots_turn_tests;
#[path = "snap/modules.rs"]
mod snap_modules;
pub use snap_modules::*;
#[path = "switch/modules.rs"]
mod switch_modules;
pub use switch_modules::*;
pub mod switches;
pub mod tailscale_ops;
mod turn_gate;
pub mod typing_locks;
#[path = "update/modules.rs"]
mod update_modules;
pub use update_modules::*;
#[path = "vault/modules.rs"]
mod vault_modules;
pub use vault_modules::*;
#[path = "versions/modules.rs"]
mod versions_modules;
pub use versions_modules::*;
pub mod wake_loop;
pub mod watch_cli;
pub mod whats_new_cli;
#[path = "work/modules.rs"]
mod work_modules;
pub use work_modules::*;

#[cfg(test)]
mod activity_mine_tests;
#[cfg(test)]
mod activity_ops_tests;
#[cfg(test)]
mod awake_follow_tests;
#[cfg(test)]
mod awake_loop_tests;
#[cfg(test)]
mod caller_session_tests;
#[cfg(test)]
mod caller_session_trailing_tests;
#[cfg(test)]
mod caller_trusted_tests;
#[cfg(test)]
mod catalog_ops_tests;
#[cfg(test)]
mod catalog_roles_tests;
#[cfg(test)]
mod chat_cli_tests;
#[cfg(test)]
mod chat_ops_tests;
#[cfg(test)]
mod chrome_ops_tests;
#[cfg(test)]
mod event_assert;
#[cfg(test)]
mod every_session_cap_tests;
#[cfg(test)]
mod every_session_notchling_tests;
#[cfg(test)]
mod every_session_tests;
#[cfg(all(test, unix))]
mod fd_testkit;
#[cfg(test)]
mod mine_cli_tests;
#[cfg(test)]
mod models_ops_tests;
#[cfg(test)]
mod organizations_ops_tests;
#[cfg(all(test, any(target_os = "macos", target_os = "linux")))]
mod process_facts_tests;
#[cfg(test)]
mod prompts_mine_tests;
#[cfg(test)]
mod setup_guard_card_tests;
#[cfg(test)]
mod setup_testkit;
#[cfg(test)]
mod test_tmp;
#[cfg(test)]
mod wake_loop_tests;
#[cfg(test)]
mod watch_cli_tests;
#[cfg(test)]
mod whats_new_cli_tests;
use cli::Command;
use layout::{client_layout, with_env_layout, Layout};
use std::path::Path;
pub const LOG_NAME: &str = "notchlingd.log";
pub fn link_work() {
    notchling_engine::delegate::miss_hook::link(notchling_work::delegate_ledger::mistakes::note);
}
pub fn run(command: Command) -> i32 {
    link_work();
    match command {
        Command::Version => {
            println!("{}", cli::version_line());
            0
        }
        Command::Help { json } => help_cli::help(json, &mut std::io::stdout()),
        Command::Capabilities { json, socket } => help_cli::capabilities(json, socket.as_deref()),
        Command::Daemon { socket } => run_daemon(socket.as_deref()),
        Command::Status { json, socket } => match client_layout(socket.as_deref(), json) {
            Ok(l) => clients::status(&l.socket, &l.data_dir.join("app"), json),
            Err(code) => code,
        },
        Command::Sessions { json, socket } => match client_layout(socket.as_deref(), json) {
            Ok(l) => clients::sessions(&l.socket, json),
            Err(code) => code,
        },
        Command::Pages {
            query,
            json,
            socket,
        } => match client_layout(socket.as_deref(), json) {
            Ok(l) => pages_cli::run(&l, &query, true, json),
            Err(code) => code,
        },
        Command::Page {
            query,
            json,
            socket,
        } => match client_layout(socket.as_deref(), json) {
            Ok(l) => pages_cli::run(&l, &query, false, json),
            Err(code) => code,
        },
        Command::Providers { json } => providers_cli::run(json, &mut std::io::stdout()),
        Command::Run { name, args } => cli::run_named(name, &args),
        Command::Read { name, args }
            if name == "accounts" && args.first().is_some_and(|w| accounts_cli::handles(w)) =>
        {
            accounts_cli::run(&args)
        }
        Command::Read { name, args }
            if name == "versions" && args.first().map(String::as_str) == Some("update") =>
        {
            versions_cli::update(&args[1..])
        }
        Command::Read { name, args }
            if name == "semantic" && args.first().is_some_and(|w| semantic_cli::handles(w)) =>
        {
            semantic_cli::dispatch(&args)
        }
        Command::Read { name, args } => reads_cli::run(&name, &args),
        Command::Service { action, dir } => service::run_service(action, dir.as_deref()),
        Command::AgySidecar => with_env_layout(None, agy_sidecar_run::run),
        Command::AgyHook { event } => with_env_layout(None, |l| agy_hook_run::run(l, &event)),
        Command::HookFence => with_env_layout(None, hook_fence::run),
        Command::HookGuard => with_env_layout(None, hook_guard::run),
        Command::HookGate => with_env_layout(None, hook_gate::run),
        Command::HookBot { run, fetch } => hook_bots::main(&run, fetch),
        Command::Hook { socket } => with_env_layout(socket.as_deref(), hook::run),
    }
}

fn layout_for(socket: Option<&Path>) -> Option<Layout> {
    let layout = Layout::from_env(socket);
    if layout.is_none() {
        eprintln!("notchling: no home folder in the environment, so no data folder");
    }
    layout
}

fn run_daemon(socket: Option<&Path>) -> i32 {
    let Some(layout) = layout_for(socket) else {
        return 1;
    };
    signals::install();
    let options = daemon::DaemonOptions {
        replaced: daemon::replaced_pid(std::env::var_os(notchling_local_api::REPLACED_ENV)),
        disk: crate::disk::env_probe(),
        ..daemon::DaemonOptions::default()
    };
    match daemon::run(layout, options, &signals::stop_requested) {
        Ok(()) => 0,
        Err(e @ daemon::DaemonError::AlreadyRunning(_)) => {
            eprintln!("notchling: {e}");
            0
        }
        Err(e) => {
            eprintln!("notchling: {e}");
            1
        }
    }
}
