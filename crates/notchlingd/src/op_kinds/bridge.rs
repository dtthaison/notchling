use super::{Family, Home};
use notchling_local_api::ops;

pub const FAMILY: Family = Family {
    homes: &[
        (ops::BRIDGE_DEVICES, Home::Quiet),
        (ops::BRIDGE_PAIR_ANSWER, Home::Called),
        (ops::BRIDGE_PAIR_BEGIN, Home::Called),
        (ops::BRIDGE_REVOKE, Home::Called),
        (ops::BRIDGE_SET, Home::Kind("switch.changed")),
        (ops::BRIDGE_STATUS, Home::Quiet),
        (ops::BRIDGE_TUNNEL_STATUS, Home::Quiet),
    ],
    reads: &[
        ops::BRIDGE_DEVICES,
        ops::BRIDGE_STATUS,
        ops::BRIDGE_TUNNEL_STATUS,
    ],
    reads_by_agents: &[
        ops::BRIDGE_DEVICES,
        ops::BRIDGE_STATUS,
        ops::BRIDGE_TUNNEL_STATUS,
    ],
    never_quiet: &[
        ops::BRIDGE_PAIR_ANSWER,
        ops::BRIDGE_PAIR_BEGIN,
        ops::BRIDGE_REVOKE,
        ops::BRIDGE_SET,
    ],
    ..Family::NONE
};
