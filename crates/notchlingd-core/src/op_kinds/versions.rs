use super::{Family, Home};
use notchling_local_api::ops;

pub const FAMILY: Family = Family {
    homes: &[
        (ops::VERSIONS_CHECK, Home::Called),
        (ops::VERSIONS_GET, Home::Called),
        (ops::VERSIONS_LATEST, Home::Quiet),
        (ops::VERSIONS_REQUEST, Home::Kind("agent.consent")),
        (ops::VERSIONS_UPDATE_LOCAL, Home::Called),
        (ops::VERSIONS_WORKERS, Home::Quiet),
    ],
    reads_by_agents: &[
        ops::VERSIONS_LATEST,
        ops::VERSIONS_WORKERS,
    ],
    never_quiet: &[
        ops::VERSIONS_CHECK,
        ops::VERSIONS_GET,
        ops::VERSIONS_REQUEST,
        ops::VERSIONS_UPDATE_LOCAL,
    ],
    reads: &[
        ops::VERSIONS_GET,
        ops::VERSIONS_LATEST,
        ops::VERSIONS_WORKERS,
    ],
    acts: &[
        ops::VERSIONS_REQUEST,
    ],
    ..Family::NONE
};
