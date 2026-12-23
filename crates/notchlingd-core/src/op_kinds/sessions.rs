use super::{Family, Home};
use notchling_local_api::ops;

pub const FAMILY: Family = Family {
    homes: &[
        (ops::SESSIONS_HISTORY, Home::Quiet),
        (ops::SESSIONS_LIST, Home::Quiet),
        (ops::SESSIONS_MESSAGE, Home::Quiet),
    ],
    never_quiet: &[
        ops::SESSIONS_HISTORY,
        ops::SESSIONS_LIST,
        ops::SESSIONS_MESSAGE,
    ],
    reads: &[
        ops::SESSIONS_HISTORY,
        ops::SESSIONS_LIST,
        ops::SESSIONS_MESSAGE,
    ],
    ..Family::NONE
};
