use super::{Family, Home};
use notchling_local_api::ops;

pub const FAMILY: Family = Family {
    homes: &[
        (ops::BOTS_REVIEW_RUN, Home::Called),
        (ops::BOTS_REVIEW_SETTINGS_APPLY, Home::Called),
        (ops::BOTS_REVIEW_SETTINGS_GET, Home::Quiet),
        (ops::BOTS_REVIEW_SETTINGS_REQUEST, Home::Called),
    ],
    reads_by_agents: &[
        ops::BOTS_REVIEW_SETTINGS_GET,
    ],
    own_quiet: &[
        ops::BOTS_REVIEW_SETTINGS_GET,
    ],
    never_quiet: &[
        ops::BOTS_REVIEW_RUN,
        ops::BOTS_REVIEW_SETTINGS_APPLY,
        ops::BOTS_REVIEW_SETTINGS_REQUEST,
    ],
    reads: &[
        ops::BOTS_REVIEW_SETTINGS_GET,
    ],
    acts: &[
        ops::BOTS_REVIEW_RUN,
        ops::BOTS_REVIEW_SETTINGS_REQUEST,
    ],
    ..Family::NONE
};
