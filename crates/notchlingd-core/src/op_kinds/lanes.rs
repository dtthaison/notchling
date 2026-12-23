use super::{Family, Home};
use notchling_local_api::ops;

pub const FAMILY: Family = Family {
    homes: &[
        (ops::LANES_CREATE, Home::Kind("lane.changed")),
        (ops::LANES_LIST, Home::Quiet),
        (ops::LANES_REMOVE, Home::Kind("lane.changed")),
        (ops::LANES_RESTART_SERVICE, Home::Called),
        (ops::LANES_SUMMARY, Home::Quiet),
        (ops::LANES_SWITCH, Home::Kind("lane.changed")),
    ],
    reads_by_agents: &[
        ops::LANES_SUMMARY,
    ],
    own_quiet: &[
        ops::LANES_SUMMARY,
    ],
    never_quiet: &[
        ops::LANES_CREATE,
        ops::LANES_REMOVE,
        ops::LANES_RESTART_SERVICE,
        ops::LANES_SWITCH,
    ],
    reads: &[
        ops::LANES_SUMMARY,
    ],
    ..Family::NONE
};
