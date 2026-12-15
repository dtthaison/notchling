use super::{Family, Home};
use notchling_local_api::ops;

pub const FAMILY: Family = Family {
    homes: &[
        (ops::BOTS_SKILL_GET, Home::Quiet),
        (ops::BOTS_SKILL_INSTALL, Home::Called),
        (ops::BOTS_SKILL_OFF, Home::Called),
        (ops::BOTS_SKILL_PREVIEW, Home::Called),
        (ops::BOTS_SKILL_REMOVE, Home::Called),
        (ops::BOTS_SKILL_REQUEST, Home::Called),
    ],
    reads_by_agents: &[
        ops::BOTS_SKILL_GET,
    ],
    own_quiet: &[
        ops::BOTS_SKILL_GET,
    ],
    never_quiet: &[
        ops::BOTS_SKILL_INSTALL,
        ops::BOTS_SKILL_OFF,
        ops::BOTS_SKILL_PREVIEW,
        ops::BOTS_SKILL_REMOVE,
        ops::BOTS_SKILL_REQUEST,
    ],
    reads: &[
        ops::BOTS_SKILL_GET,
    ],
    acts: &[
        ops::BOTS_SKILL_OFF,
        ops::BOTS_SKILL_PREVIEW,
        ops::BOTS_SKILL_REMOVE,
        ops::BOTS_SKILL_REQUEST,
    ],
    ..Family::NONE
};
