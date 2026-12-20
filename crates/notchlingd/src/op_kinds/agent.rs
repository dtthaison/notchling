use super::{Family, Home};
use notchling_local_api::ops;

pub const FAMILY: Family = Family {
    homes: &[
        (ops::AGENT_ENDPOINT_REMOVE, Home::Called),
        (ops::AGENT_ENDPOINT_REQUEST, Home::Kind("agent.consent")),
        (ops::AGENT_ENDPOINT_SAVE, Home::Called),
        (ops::AGENT_ENDPOINT_TEST, Home::Called),
        (ops::AGENT_ENDPOINTS, Home::Called),
        (ops::AGENT_MCP_LIST, Home::Called),
        (ops::AGENT_MCP_REMOVE, Home::Called),
        (ops::AGENT_MCP_REQUEST, Home::Kind("agent.consent")),
        (ops::AGENT_MCP_SET, Home::Called),
        (ops::AGENT_PERMISSION, Home::Called),
        (ops::AGENT_REVIEWED, Home::Kind("agent.auto_reviewed")),
        (ops::AGENT_SET_OPTION, Home::Called),
        (ops::AGENT_STATE, Home::Quiet),
        (ops::AGENT_TRUST, Home::Called),
    ],
    never_quiet: &[
        ops::AGENT_ENDPOINT_REMOVE,
        ops::AGENT_ENDPOINT_REQUEST,
        ops::AGENT_ENDPOINT_SAVE,
        ops::AGENT_ENDPOINT_TEST,
        ops::AGENT_ENDPOINTS,
        ops::AGENT_MCP_LIST,
        ops::AGENT_MCP_REMOVE,
        ops::AGENT_MCP_REQUEST,
        ops::AGENT_MCP_SET,
        ops::AGENT_PERMISSION,
        ops::AGENT_REVIEWED,
        ops::AGENT_SET_OPTION,
        ops::AGENT_STATE,
        ops::AGENT_TRUST,
    ],
    reads: &[
        ops::AGENT_ENDPOINTS,
        ops::AGENT_MCP_LIST,
        ops::AGENT_REVIEWED,
    ],
    acts: &[
        ops::AGENT_ENDPOINT_REQUEST,
        ops::AGENT_ENDPOINT_TEST,
        ops::AGENT_MCP_REQUEST,
    ],
    ..Family::NONE
};
