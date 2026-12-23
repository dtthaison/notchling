use super::{Family, Home};
use notchling_local_api::ops;

pub const FAMILY: Family = Family {
    homes: &[
        (ops::PROJECTS_AUTONOMY, Home::Quiet),
        (
            ops::PROJECTS_AUTONOMY_REQUEST_SET,
            Home::Kind("agent.consent"),
        ),
        (ops::PROJECTS_AUTONOMY_SET, Home::Called),
        (ops::PROJECTS_GET, Home::Quiet),
        (ops::PROJECTS_LIST, Home::Quiet),
        (ops::PROJECTS_RULES, Home::Quiet),
        (ops::PROJECTS_RULES_REQUEST_SET, Home::Kind("agent.consent")),
        (ops::PROJECTS_RULES_SET, Home::Called),
        (ops::PROJECTS_SET, Home::Called),
    ],
    reads_by_agents: &[
        ops::PROJECTS_AUTONOMY,
        ops::PROJECTS_GET,
        ops::PROJECTS_LIST,
        ops::PROJECTS_RULES,
    ],
    own_quiet: &[
        ops::PROJECTS_AUTONOMY,
        ops::PROJECTS_GET,
        ops::PROJECTS_LIST,
        ops::PROJECTS_RULES,
    ],
    never_quiet: &[
        ops::PROJECTS_AUTONOMY_REQUEST_SET,
        ops::PROJECTS_AUTONOMY_SET,
        ops::PROJECTS_RULES_REQUEST_SET,
        ops::PROJECTS_RULES_SET,
        ops::PROJECTS_SET,
    ],
    reads: &[
        ops::PROJECTS_AUTONOMY,
        ops::PROJECTS_GET,
        ops::PROJECTS_LIST,
        ops::PROJECTS_RULES,
    ],
    acts: &[
        ops::PROJECTS_AUTONOMY_REQUEST_SET,
        ops::PROJECTS_RULES_REQUEST_SET,
        ops::PROJECTS_SET,
    ],
};
