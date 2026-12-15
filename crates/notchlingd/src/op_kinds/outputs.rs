use super::{Family, Home};
use notchling_local_api::ops;

pub const FAMILY: Family = Family {
    homes: &[
        (ops::OUTPUTS_GET, Home::Quiet),
        (ops::OUTPUTS_LIST, Home::Quiet),
        (ops::OUTPUTS_PIN, Home::Called),
        (ops::OUTPUTS_REMOVE, Home::Kind("agent.consent")),
    ],
    reads_by_agents: &[
        ops::OUTPUTS_GET,
        ops::OUTPUTS_LIST,
    ],
    own_quiet: &[
        ops::OUTPUTS_GET,
        ops::OUTPUTS_LIST,
    ],
    never_quiet: &[
        ops::OUTPUTS_PIN,
        ops::OUTPUTS_REMOVE,
    ],
    reads: &[
        ops::OUTPUTS_GET,
        ops::OUTPUTS_LIST,
    ],
    acts: &[
        ops::OUTPUTS_PIN,
        ops::OUTPUTS_REMOVE,
    ],
    ..Family::NONE
};
