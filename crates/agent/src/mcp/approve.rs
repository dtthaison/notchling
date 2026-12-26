use super::approvals::Approvals;
use super::config::{Origin, Server};
use crate::permission::{Answer, Prompter};
use crate::rules::Rules;

pub(crate) struct Outcome {
    pub servers: Vec<Server>,
    pub notes: Vec<String>,
    pub waiting: Vec<String>,
}

pub(crate) fn run(
    servers: Vec<Server>,
    approvals: &Approvals,
    rules: &Rules,
    prompter: Option<&dyn Prompter>,
    now: u64,
) -> Outcome {
    let mut out = Outcome {
        servers: Vec::new(),
        notes: Vec::new(),
        waiting: Vec::new(),
    };
    for server in servers {
        let hash = server.hash();
        if approvals.contains(&hash)
            || (server.origin != Origin::Folder && rules.flag_allows_server(&server.name))
        {
            out.servers.push(server);
            continue;
        }
        let Some(prompter) = prompter else {
            let how = if server.origin != Origin::Folder {
                format!(
                    "Approve it in a terminal session, or pass --allow 'mcp__{}'.",
                    server.shown_name()
                )
            } else {
                "Approve it in a terminal session.".to_string()
            };
            out.waiting.push(server.shown_name());
            out.notes.push(format!(
                "MCP server {} ({}) isn't approved, so it's off. {how}",
                server.shown_name(),
                server.origin.name()
            ));
            continue;
        };
        let detail = format!(
            "start the MCP server {} from {}: {}",
            server.shown_name(),
            server.origin.name(),
            server.describe()
        );
        match prompter.confirm_with_always("MCP server", &detail, true) {
            Answer::Always => {
                if let Err(message) = approvals.add(&hash, &server.name, now) {
                    out.notes.push(message);
                }
                out.servers.push(server);
            }
            Answer::Yes | Answer::Session => out.servers.push(server),
            Answer::No | Answer::Unanswered => {
                out.waiting.push(server.shown_name());
                out.notes.push(format!(
                    "MCP server {} was not approved, so it's off.",
                    server.shown_name()
                ));
            }
        }
    }
    out
}
