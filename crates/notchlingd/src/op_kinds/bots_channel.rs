use super::{Family, Home};
use notchling_local_api::ops;

pub const FAMILY: Family = Family {
    homes: &[
        (ops::BOTS_CHANNEL_ADD, Home::Kind("vault.entry_changed")),
        (ops::BOTS_CHANNEL_PAIR, Home::Called),
        (ops::BOTS_CHANNEL_PAIR_REQUEST, Home::Called),
        (ops::BOTS_CHANNEL_REMOVE, Home::Kind("vault.entry_changed")),
        (ops::BOTS_CHANNEL_REQUEST, Home::Called),
    ],
    never_quiet: &[
        ops::BOTS_CHANNEL_ADD,
        ops::BOTS_CHANNEL_PAIR,
        ops::BOTS_CHANNEL_PAIR_REQUEST,
        ops::BOTS_CHANNEL_REMOVE,
        ops::BOTS_CHANNEL_REQUEST,
    ],
    acts: &[
        ops::BOTS_CHANNEL_PAIR_REQUEST,
        ops::BOTS_CHANNEL_REMOVE,
        ops::BOTS_CHANNEL_REQUEST,
    ],
    ..Family::NONE
};
