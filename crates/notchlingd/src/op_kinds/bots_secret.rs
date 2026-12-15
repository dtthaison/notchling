use super::{Family, Home};
use notchling_local_api::ops;

pub const FAMILY: Family = Family {
    homes: &[
        (ops::BOTS_SECRET_LIST, Home::Quiet),
        (ops::BOTS_SECRET_REQUEST, Home::Kind("vault.secret_requested")),
        (ops::BOTS_SECRET_REVOKE, Home::Kind("vault.entry_changed")),
        (ops::BOTS_SECRET_SHARE, Home::Kind("vault.entry_changed")),
        (ops::BOTS_SECRET_SHARE_REQUEST, Home::Kind("vault.secret_requested")),
    ],
    reads_by_agents: &[
        ops::BOTS_SECRET_LIST,
    ],
    own_quiet: &[
        ops::BOTS_SECRET_LIST,
    ],
    never_quiet: &[
        ops::BOTS_SECRET_REQUEST,
        ops::BOTS_SECRET_REVOKE,
        ops::BOTS_SECRET_SHARE,
        ops::BOTS_SECRET_SHARE_REQUEST,
    ],
    reads: &[
        ops::BOTS_SECRET_LIST,
    ],
    acts: &[
        ops::BOTS_SECRET_REQUEST,
        ops::BOTS_SECRET_REVOKE,
        ops::BOTS_SECRET_SHARE_REQUEST,
    ],
    ..Family::NONE
};
