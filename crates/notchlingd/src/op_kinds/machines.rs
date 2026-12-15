use super::{Family, Home};
use notchling_local_api::ops;

pub const FAMILY: Family = Family {
    homes: &[
        (ops::MACHINES_APPLY, Home::Called),
        (ops::MACHINES_CHECK, Home::Called),
        (ops::MACHINES_LIST, Home::Called),
        (ops::MACHINES_PEERS, Home::Called),
        (ops::MACHINES_PLAN, Home::Called),
        (ops::MACHINES_REMOTE, Home::Called),
        (ops::MACHINES_REQUEST, Home::Kind("agent.consent")),
        (ops::MACHINES_UPDATE, Home::Kind("agent.consent")),
        (ops::MACHINES_UPDATE_STATUS, Home::Called),
    ],
    never_quiet: &[
        ops::MACHINES_APPLY,
        ops::MACHINES_CHECK,
        ops::MACHINES_LIST,
        ops::MACHINES_PEERS,
        ops::MACHINES_PLAN,
        ops::MACHINES_REMOTE,
        ops::MACHINES_REQUEST,
        ops::MACHINES_UPDATE,
        ops::MACHINES_UPDATE_STATUS,
    ],
    reads: &[
        ops::MACHINES_CHECK,
        ops::MACHINES_LIST,
        ops::MACHINES_PEERS,
        ops::MACHINES_PLAN,
        ops::MACHINES_REMOTE,
        ops::MACHINES_UPDATE_STATUS,
    ],
    acts: &[
        ops::MACHINES_REQUEST,
        ops::MACHINES_UPDATE,
    ],
    ..Family::NONE
};
