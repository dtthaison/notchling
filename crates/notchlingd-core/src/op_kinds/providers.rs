use super::{Family, Home};
use notchling_local_api::ops;

pub const FAMILY: Family = Family {
    homes: &[
        (ops::PROVIDERS_ADD_BEGIN, Home::Called),
        (ops::PROVIDERS_ADD_CANCEL, Home::Called),
        (ops::PROVIDERS_LIST, Home::Quiet),
        (ops::PROVIDERS_REFRESH, Home::Called),
        (ops::PROVIDERS_REMOVE, Home::Called),
        (ops::PROVIDERS_SWITCH, Home::Called),
        (ops::PROVIDERS_USAGE, Home::Quiet),
    ],
    never_quiet: &[
        ops::PROVIDERS_ADD_BEGIN,
        ops::PROVIDERS_ADD_CANCEL,
        ops::PROVIDERS_REFRESH,
        ops::PROVIDERS_REMOVE,
        ops::PROVIDERS_SWITCH,
    ],
    ..Family::NONE
};
