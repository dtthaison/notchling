use super::{Family, Home};
use notchling_local_api::ops;

pub const FAMILY: Family = Family {
    homes: &[
        (ops::RELEASE_CUT, Home::Called),
        (ops::RELEASE_PROMOTE, Home::Called),
        (ops::RELEASE_SMOKE_RECORD, Home::Called),
        (ops::RELEASE_SMOKE_RUN, Home::Called),
        (ops::RELEASE_SMOKE_STATUS, Home::Quiet),
        (ops::RELEASE_SWITCH_OFF, Home::Called),
        (ops::RELEASE_SWITCH_ON, Home::Called),
    ],
    reads_by_agents: &[ops::RELEASE_SMOKE_STATUS],
    own_quiet: &[ops::RELEASE_SMOKE_STATUS],
    never_quiet: &[
        ops::RELEASE_CUT,
        ops::RELEASE_PROMOTE,
        ops::RELEASE_SMOKE_RECORD,
        ops::RELEASE_SMOKE_RUN,
        ops::RELEASE_SWITCH_OFF,
        ops::RELEASE_SWITCH_ON,
    ],
    reads: &[ops::RELEASE_SMOKE_STATUS],
    acts: &[
        ops::RELEASE_CUT,
        ops::RELEASE_PROMOTE,
        ops::RELEASE_SMOKE_RECORD,
        ops::RELEASE_SMOKE_RUN,
        ops::RELEASE_SWITCH_OFF,
    ],
};
