use super::{Family, Home};
use notchling_local_api::ops;

pub const FAMILY: Family = Family {
    homes: &[
        (ops::PROJECTS_GET, Home::Quiet),
        (ops::PROJECTS_LIST, Home::Quiet),
        (ops::PROJECTS_SET, Home::Called),
    ],
    reads_by_agents: &[
        ops::PROJECTS_GET,
        ops::PROJECTS_LIST,
    ],
    own_quiet: &[
        ops::PROJECTS_GET,
        ops::PROJECTS_LIST,
    ],
    never_quiet: &[
        ops::PROJECTS_SET,
    ],
    reads: &[
        ops::PROJECTS_GET,
        ops::PROJECTS_LIST,
    ],
    acts: &[
        ops::PROJECTS_SET,
    ],
    ..Family::NONE
};
