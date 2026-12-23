use super::{Family, Home};
use notchling_local_api::ops;

pub const FAMILY: Family = Family {
    homes: &[
        (ops::LOG_AUDIT_DELETE, Home::Kind("audit.pruned")),
        (ops::LOG_CHAIN_START, Home::Kind("audit.chain_started")),
        (ops::LOG_VERIFY, Home::Quiet),
    ],
    never_quiet: &[
        ops::LOG_AUDIT_DELETE,
        ops::LOG_CHAIN_START,
        ops::LOG_VERIFY,
    ],
    reads: &[
        ops::LOG_VERIFY,
    ],
    ..Family::NONE
};
