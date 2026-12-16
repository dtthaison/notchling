use super::{Family, Home};
use notchling_local_api::ops;

pub const FAMILY: Family = Family {
    homes: &[
        (ops::EMBED_FETCH, Home::Called),
        (ops::EMBED_FETCH_CANCEL, Home::Called),
        (ops::EMBED_REFRESH, Home::Called),
        (ops::EMBED_REMOVE, Home::Called),
        (ops::EMBED_REQUEST, Home::Kind("agent.consent")),
        (ops::EMBED_SETTINGS, Home::Quiet),
        (ops::EMBED_STATUS, Home::Quiet),
    ],
    never_quiet: &[
        ops::EMBED_FETCH,
        ops::EMBED_FETCH_CANCEL,
        ops::EMBED_REFRESH,
        ops::EMBED_REMOVE,
        ops::EMBED_REQUEST,
        ops::EMBED_SETTINGS,
        ops::EMBED_STATUS,
    ],
    reads: &[
        ops::EMBED_STATUS,
    ],
    acts: &[
        ops::EMBED_REQUEST,
    ],
    ..Family::NONE
};
