use super::{Family, Home};
use notchling_local_api::ops;

pub const FAMILY: Family = Family {
    homes: &[
        (ops::BOTS_PAGE_MAKE, Home::Called),
        (ops::BOTS_PAGE_PUBLISH, Home::Called),
        (ops::BOTS_PAGE_PUBLISH_REQUEST, Home::Called),
        (ops::BOTS_PAGE_REMOVE, Home::Called),
    ],
    never_quiet: &[
        ops::BOTS_PAGE_MAKE,
        ops::BOTS_PAGE_PUBLISH,
        ops::BOTS_PAGE_PUBLISH_REQUEST,
        ops::BOTS_PAGE_REMOVE,
    ],
    acts: &[
        ops::BOTS_PAGE_MAKE,
        ops::BOTS_PAGE_PUBLISH_REQUEST,
        ops::BOTS_PAGE_REMOVE,
    ],
    ..Family::NONE
};
