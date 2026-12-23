use super::{Family, Home};
use notchling_local_api::ops;

pub const FAMILY: Family = Family {
    homes: &[
        (ops::UPDATE_CHECK, Home::Called),
        (ops::UPDATE_DOWNLOAD, Home::Called),
        (ops::UPDATE_INSTALL, Home::Kind("agent.consent")),
        (ops::UPDATE_REDEEM, Home::Called),
        (ops::UPDATE_STATUS, Home::Called),
    ],
    never_quiet: &[
        ops::UPDATE_CHECK,
        ops::UPDATE_DOWNLOAD,
        ops::UPDATE_INSTALL,
        ops::UPDATE_REDEEM,
        ops::UPDATE_STATUS,
    ],
    reads: &[ops::UPDATE_STATUS],
    acts: &[
        ops::UPDATE_CHECK,
        ops::UPDATE_DOWNLOAD,
        ops::UPDATE_INSTALL,
        ops::UPDATE_REDEEM,
    ],
    ..Family::NONE
};
