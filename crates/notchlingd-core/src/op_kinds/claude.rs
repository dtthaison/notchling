use super::{Family, Home};
use notchling_local_api::ops;

pub const FAMILY: Family = Family {
    homes: &[
        (ops::CLAUDE_MCP_ADD, Home::Called),
        (ops::CLAUDE_MCP_LIST, Home::Called),
        (ops::CLAUDE_MCP_LOGIN, Home::Called),
        (ops::CLAUDE_MCP_REMOVE, Home::Called),
        (ops::CLAUDE_MCP_REQUEST, Home::Kind("agent.consent")),
    ],
    never_quiet: &[
        ops::CLAUDE_MCP_ADD,
        ops::CLAUDE_MCP_LIST,
        ops::CLAUDE_MCP_LOGIN,
        ops::CLAUDE_MCP_REMOVE,
        ops::CLAUDE_MCP_REQUEST,
    ],
    reads: &[
        ops::CLAUDE_MCP_LIST,
    ],
    acts: &[
        ops::CLAUDE_MCP_REQUEST,
    ],
    ..Family::NONE
};
