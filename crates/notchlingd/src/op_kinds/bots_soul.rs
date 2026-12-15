use super::{Family, Home};
use notchling_local_api::ops;

pub const FAMILY: Family = Family {
    homes: &[
        (ops::BOTS_SOUL_APPLY, Home::Called),
        (ops::BOTS_SOUL_GET, Home::Quiet),
        (ops::BOTS_SOUL_HISTORY, Home::Quiet),
        (ops::BOTS_SOUL_PROPOSE, Home::Called),
        (ops::BOTS_SOUL_REVERT_REQUEST, Home::Called),
    ],
    reads_by_agents: &[
        ops::BOTS_SOUL_GET,
        ops::BOTS_SOUL_HISTORY,
    ],
    own_quiet: &[
        ops::BOTS_SOUL_GET,
        ops::BOTS_SOUL_HISTORY,
    ],
    never_quiet: &[
        ops::BOTS_SOUL_APPLY,
        ops::BOTS_SOUL_PROPOSE,
        ops::BOTS_SOUL_REVERT_REQUEST,
    ],
    reads: &[
        ops::BOTS_SOUL_GET,
        ops::BOTS_SOUL_HISTORY,
    ],
    acts: &[
        ops::BOTS_SOUL_PROPOSE,
        ops::BOTS_SOUL_REVERT_REQUEST,
    ],
    ..Family::NONE
};
