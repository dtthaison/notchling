use super::{Family, Home};
use notchling_local_api::ops;

pub const FAMILY: Family = Family {
    homes: &[
        (ops::CONSENT_ANSWER, Home::Called),
        (ops::CONSENT_CANCEL, Home::Called),
        (ops::CONSENT_GET, Home::Quiet),
        (ops::CONSENT_LIST, Home::Quiet),
        (ops::CONSENT_MINE, Home::Quiet),
        (ops::CONSENT_OPENED, Home::Called),
    ],
    own_quiet: &[
        ops::CONSENT_LIST,
    ],
    never_quiet: &[
        ops::CONSENT_ANSWER,
        ops::CONSENT_CANCEL,
        ops::CONSENT_GET,
        ops::CONSENT_MINE,
        ops::CONSENT_OPENED,
    ],
    reads: &[
        ops::CONSENT_GET,
        ops::CONSENT_MINE,
    ],
    acts: &[
        ops::CONSENT_CANCEL,
    ],
    ..Family::NONE
};
