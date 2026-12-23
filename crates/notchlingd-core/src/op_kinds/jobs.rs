use super::{Family, Home};
use notchling_local_api::ops;

pub const FAMILY: Family = Family {
    homes: &[
        (ops::JOBS_GET, Home::Quiet),
        (ops::JOBS_MINE, Home::Quiet),
        (ops::JOBS_RETURN, Home::Kind("agent.consent")),
        (ops::JOBS_STOP, Home::Kind("agent.consent")),
        (ops::JOBS_TAIL, Home::Kind("agent.consent")),
    ],
    reads_by_agents: &[
        ops::JOBS_GET,
        ops::JOBS_MINE,
    ],
    never_quiet: &[
        ops::JOBS_RETURN,
        ops::JOBS_STOP,
        ops::JOBS_TAIL,
    ],
    reads: &[
        ops::JOBS_GET,
        ops::JOBS_MINE,
    ],
    acts: &[
        ops::JOBS_RETURN,
        ops::JOBS_STOP,
        ops::JOBS_TAIL,
    ],
    ..Family::NONE
};
