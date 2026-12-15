use super::{Family, Home};
use notchling_local_api::ops;

pub const FAMILY: Family = Family {
    homes: &[
        (ops::BOTS_MEDIA_GET, Home::Quiet),
        (ops::BOTS_MEDIA_LIST, Home::Quiet),
        (ops::BOTS_MEDIA_PIN, Home::Called),
        (ops::BOTS_MEDIA_PUT, Home::Called),
        (ops::BOTS_MEDIA_READ, Home::Quiet),
        (ops::BOTS_MEDIA_REMOVE, Home::Called),
        (ops::BOTS_MEDIA_THUMB, Home::Quiet),
    ],
    reads_by_agents: &[
        ops::BOTS_MEDIA_GET,
        ops::BOTS_MEDIA_LIST,
        ops::BOTS_MEDIA_READ,
        ops::BOTS_MEDIA_THUMB,
    ],
    own_quiet: &[
        ops::BOTS_MEDIA_GET,
        ops::BOTS_MEDIA_LIST,
        ops::BOTS_MEDIA_READ,
        ops::BOTS_MEDIA_THUMB,
    ],
    never_quiet: &[
        ops::BOTS_MEDIA_PIN,
        ops::BOTS_MEDIA_PUT,
        ops::BOTS_MEDIA_REMOVE,
    ],
    reads: &[
        ops::BOTS_MEDIA_GET,
        ops::BOTS_MEDIA_LIST,
        ops::BOTS_MEDIA_READ,
        ops::BOTS_MEDIA_THUMB,
    ],
    acts: &[
        ops::BOTS_MEDIA_PIN,
        ops::BOTS_MEDIA_REMOVE,
    ],
    ..Family::NONE
};
