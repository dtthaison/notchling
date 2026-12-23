use crate::layout::Layout;
use notchling_agent::cli::{self, Deps};
use notchling_agent::mcp::vault::Vault;
use notchling_agent::secrets::ProcessEnv;
use notchling_engine::providers::http_stream::TlsStream;
use std::sync::atomic::AtomicBool;
use std::sync::Arc;

pub(crate) fn daemon_mcp(args: &[String]) -> bool {
    match args.split_first() {
        Some((first, rest)) if first == "mcp" => {
            matches!(
                rest.first().map(String::as_str),
                Some("request" | "servers")
            ) || crate::agent_mcp_cli::asks_for_help(rest)
        }
        _ => false,
    }
}

pub fn run(args: &[String]) -> i32 {
    if args.first().map(String::as_str) == Some("endpoint") {
        return crate::agent_endpoint_cli::run(&args[1..]);
    }
    if daemon_mcp(args) {
        return crate::agent_mcp_cli::run(&args[1..]);
    }
    let layout = Layout::from_env(None);
    let default_home = layout.as_ref().map_or_else(
        || std::env::temp_dir().join("notchling-agent"),
        |layout| layout.data_dir.join("agent"),
    );
    if let Some(layout) = &layout {
        crate::agent_skills::for_args(args, &default_home, &layout.codex_dir());
    }
    let cancel = Arc::new(AtomicBool::new(false));
    crate::delegate_cli::stop_on_signals(cancel.clone());
    let socket = layout.as_ref().map(|l| l.socket.clone());
    let held = crate::agent_vault::HeldKeys::take(socket.clone());
    let has_key = held.is_some();
    let vault: Arc<dyn Vault> = match held {
        Some(held) => Arc::new(held),
        None => Arc::new(crate::agent_vault::DaemonVault { socket }),
    };
    let mut deps = Deps {
        env: Box::new(ProcessEnv),
        http: Arc::new(TlsStream),
        cancel,
        default_home,
        retry: None,
        interactive: std::io::IsTerminal::is_terminal(&std::io::stdin())
            && std::io::IsTerminal::is_terminal(&std::io::stdout()),
        terminal: Some((
            Box::new(std::io::BufReader::new(std::io::stdin())),
            Box::new(std::io::stdout()),
        )),
        vault: Some(vault),
    };
    let location = layout
        .as_ref()
        .map(|l| (l.data_dir.as_path(), l.socket.as_path()));
    let (mut out, mut err) = (std::io::stdout(), std::io::stderr());
    if !has_key {
        let ran = crate::agent_with_key::run(args, &deps, location, &mut out, &mut err);
        if let Some(code) = ran {
            return code;
        }
    }
    cli::run_with_paths(args, &mut deps, &mut out, &mut err, location)
}
