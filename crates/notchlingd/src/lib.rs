#![allow(clippy::result_large_err)]
pub use notchling_notchlingd_bots::*;
#[path = "account/modules.rs"]
mod account_modules;
pub use account_modules::*;
#[path = "accounts/modules.rs"]
mod accounts_modules;
pub use accounts_modules::*;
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
pub mod awake_ops;
#[path = "bridge/modules.rs"]
mod bridge_modules;
pub use bridge_modules::*;
pub mod capabilities_ops;
pub mod chat_cli;
pub mod chat_ops;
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
#[path = "cost/modules.rs"]
mod cost_modules;
pub use cost_modules::*;
#[cfg(test)]
#[path = "commands/tests.rs"]
mod commands_tests;
pub mod daemon;
#[path = "daemon/modules.rs"]
mod daemon_modules;
pub use daemon_modules::*;
#[cfg(test)]
#[path = "daemon/routes_tests.rs"]
mod daemon_routes_tests;
#[path = "delegate/modules.rs"]
mod delegate_modules;
#[cfg(test)]
#[path = "op_kinds_tests.rs"]
mod op_kinds_tests;
pub use delegate_modules::*;
pub mod diagnostics;
#[path = "embed/modules.rs"]
mod embed_modules;
pub use embed_modules::*;
pub mod file_asks;
pub mod file_cli;
#[cfg(test)]
#[path = "git/ops_listed_tests.rs"]
mod git_ops_listed_tests;
pub mod help_cli;
#[path = "hook/modules.rs"]
mod hook_modules;
pub use hook_modules::*;
pub mod host_id;
#[path = "install/modules.rs"]
mod install_modules;
pub use install_modules::*;
#[path = "job/modules.rs"]
mod job_modules;
pub use job_modules::*;
#[path = "log/modules.rs"]
mod log_modules;
pub use log_modules::*;
pub mod mine_cli;
pub mod model_asks;
pub mod models_cli;
pub mod models_ops;
pub mod network_cli;
pub mod not_built;
#[path = "outbox/modules.rs"]
mod outbox_modules;
pub use outbox_modules::*;
#[path = "pages/modules.rs"]
mod pages_modules;
pub use pages_modules::*;
pub mod phase8_cli;
pub mod postmen_wiring;
pub mod project_cli;
#[path = "providers/modules.rs"]
mod providers_modules;
pub use providers_modules::*;
#[path = "reads/modules.rs"]
mod reads_modules;
pub use reads_modules::*;
#[path = "reload/modules.rs"]
mod reload_modules;
pub use reload_modules::*;
#[path = "search/modules.rs"]
mod search_modules;
use search_modules::*;
pub mod semantic_cli;
pub mod service;
#[path = "session/modules.rs"]
mod session_modules;
pub use session_modules::*;
mod sessions_args;
#[path = "shells/modules.rs"]
mod shells_modules;
pub use shells_modules::*;
pub mod signals;
#[cfg(test)]
pub(crate) mod slots_turn_tests;
#[path = "snap/modules.rs"]
mod snap_modules;
pub use snap_modules::*;
#[path = "switch/modules.rs"]
mod switch_modules;
pub use switch_modules::*;
pub mod tailscale_ops;
pub mod turns_wiring;
#[path = "update/modules.rs"]
mod update_modules;
pub use update_modules::*;
#[path = "versions/modules.rs"]
mod versions_modules;
pub use versions_modules::*;
#[cfg(test)]
mod awake_follow_tests;
#[cfg(test)]
mod awake_loop_tests;
#[cfg(test)]
mod chat_cli_tests;
#[cfg(test)]
mod chat_ops_tests;
#[cfg(test)]
mod daemon_options_tests;
#[cfg(test)]
mod ending_tests;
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
mod setup_guard_card_tests;
#[cfg(test)]
mod wake_loop_tests;
pub mod whats_new_cli;
#[cfg(test)]
mod whats_new_cli_tests;
use cli::Command;
pub use layout::LOG_NAME;
use layout::{client_layout, with_env_layout, Layout};
use notchling_local_api::lock::{lock_path_for, InstanceLock};
use notchling_local_api::restarts::Restarts;
use std::ffi::OsStr;
use std::path::Path;
use std::time::{Duration, Instant};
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

pub(crate) fn say(line: &str) {
    eprintln!("notchling: {line}");
}

fn layout_for(socket: Option<&Path>) -> Option<Layout> {
    let layout = Layout::from_env(socket);
    if layout.is_none() {
        eprintln!("notchling: no home folder in the environment, so no data folder");
    }
    layout
}

fn daemon_options() -> daemon::DaemonOptions {
    daemon::DaemonOptions {
        replaced: daemon::replaced_pid(std::env::var_os(notchling_local_api::REPLACED_ENV)),
        disk: crate::disk::env_probe(),
        running: Some(&notchling_engine::vault::exec::RUNNING),
        pids: notchling_work::checks::pids::Pids::everyone(),
        ..daemon::DaemonOptions::default()
    }
}

fn run_daemon(socket: Option<&Path>) -> i32 {
    notchling_platform::caller_env::drop_own();
    let Some(layout) = layout_for(socket) else {
        return 1;
    };
    signals::install();
    let began = Instant::now();
    let ran = daemon::run(layout.clone(), daemon_options(), &signals::stop_requested);
    if let Err(e) = &ran {
        eprintln!("notchling: {e}");
    }
    let service = std::env::var_os("XPC_SERVICE_NAME");
    let ends = || ending(&ran, service.as_deref(), signals::stop_requested());
    if matches!(ran, Err(daemon::DaemonError::HeardNobody(_))) && ends() == Ending::Crash {
        let clocks = Clocks {
            now: &log_bus::wall_ms,
            up: &|| began.elapsed(),
            asked: &signals::stop_requested,
            taken: &|| another_daemon_holds(&layout),
            rest: &|| std::thread::sleep(REST),
        };
        let mut restarts = Restarts::beside(&layout.socket);
        if rest_until_it_may_end(&mut restarts, &clocks) == Rested::Taken {
            return 0;
        }
    }
    match ends() {
        Ending::Exit(code) => code,
        Ending::Crash => std::process::abort(),
    }
}

struct Clocks<'a> {
    now: &'a dyn Fn() -> i64,
    up: &'a dyn Fn() -> Duration,
    asked: &'a dyn Fn() -> bool,
    taken: &'a dyn Fn() -> bool,
    rest: &'a dyn Fn(),
}

const REST: Duration = Duration::from_millis(500);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Rested {
    Over,
    Taken,
}

fn rest_until_it_may_end(restarts: &mut Restarts, clocks: &Clocks) -> Rested {
    while !(clocks.asked)() {
        if (clocks.taken)() {
            return Rested::Taken;
        }
        if restarts.may_end((clocks.now)(), (clocks.up)()) {
            break;
        }
        (clocks.rest)();
    }
    restarts.ended();
    Rested::Over
}

fn another_daemon_holds(layout: &Layout) -> bool {
    let held = |lock: &Path| matches!(InstanceLock::try_acquire(lock), Ok(None));
    let serves = layout.socket.exists() && held(&lock_path_for(&layout.socket));
    serves || layout.data_lock().is_some_and(|lock| held(&lock))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Ending {
    Exit(i32),
    Crash,
}

fn ending(ran: &Result<(), daemon::DaemonError>, service: Option<&OsStr>, asked: bool) -> Ending {
    use daemon::DaemonError::{AlreadyRunning, HeardNobody, Io, ServedNobody};
    let launchd = service == Some(OsStr::new(service::LABEL));
    match ran {
        Ok(()) | Err(AlreadyRunning(_)) => Ending::Exit(0),
        Err(ServedNobody | HeardNobody(_)) if asked => Ending::Exit(0),
        Err(ServedNobody | HeardNobody(_)) if launchd => Ending::Crash,
        Err(ServedNobody | HeardNobody(_) | Io(_)) => Ending::Exit(1),
    }
}
