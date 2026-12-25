use std::path::Path;

const LISTED: usize = 20;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum ServerState {
    Started,
    Failed(Option<String>),
    Waiting,
}

#[derive(Default)]
pub(crate) struct Facts {
    pub sandbox: bool,
    pub network: bool,
    pub small: bool,
    pub mcp: bool,
    pub servers: Vec<(String, ServerState)>,
}

pub(crate) fn context(folder: &Path, date: &str, facts: &Facts) -> String {
    let mut text = format!("Folder: {}\nDate: {date}", folder.display());
    for line in lines(facts) {
        text.push('\n');
        text.push_str(&line);
    }
    text
}

fn lines(facts: &Facts) -> Vec<String> {
    let mut out = Vec::new();
    if facts.sandbox {
        out.push(sandbox_line(facts.network, facts.small).to_string());
    }
    if facts.mcp && !facts.small {
        server_lines(&facts.servers, &mut out);
    }
    out
}

fn sandbox_line(network: bool, small: bool) -> &'static str {
    match (small, network) {
        (false, false) => "Commands run in a sandbox: they write only in the working folder and temporary folders and have no network, not even to a port of this computer, so a local server looks stopped from inside. For a command that needs only the network, call Bash with network: true. For one that needs more, call it with unsandboxed: true and the user is asked.",
        (false, true) => "Commands run in a sandbox: they write only in the working folder and temporary folders. For a command that needs more, call Bash with unsandboxed: true and the user is asked.",
        (true, false) => "Commands run in a sandbox that writes only here and in temporary folders and has no network, so local servers look stopped; for a command that needs only the network, call Bash with network: true, and for more with unsandboxed: true to ask the user.",
        (true, true) => "Commands run in a sandbox that writes only here and in temporary folders; for more, call Bash with unsandboxed: true to ask the user.",
    }
}

fn server_lines(servers: &[(String, ServerState)], out: &mut Vec<String>) {
    if servers.is_empty() {
        out.push("No MCP servers are set up. Don't guess a package: the user adds one in Notchling's settings for this agent or with \"notchling agent mcp add <name> -- <command>\", and \"notchling agent mcp import --from claude\" copies the ones of Claude Code.".to_string());
        return;
    }
    let listed = &servers[..servers.len().min(LISTED)];
    let started: Vec<&str> = listed
        .iter()
        .filter(|(_, state)| *state == ServerState::Started)
        .map(|(name, _)| name.as_str())
        .collect();
    if !started.is_empty() {
        out.push(format!("MCP servers: {}.", started.join(", ")));
    }
    for (name, state) in listed {
        match state {
            ServerState::Started => {}
            ServerState::Failed(None) => out.push(format!("MCP server {name} didn't start.")),
            ServerState::Failed(Some(cause)) => {
                out.push(format!("MCP server {name} didn't start ({cause})."))
            }
            ServerState::Waiting => {
                out.push(format!("MCP server {name} waits for the user's approval."))
            }
        }
    }
    let left = servers.len() - listed.len();
    if left > 0 {
        out.push(format!("More MCP servers, not listed here: {left}."));
    }
}

#[cfg(test)]
#[path = "session_facts_tests.rs"]
mod tests;
