use super::{Family, Home};
use notchling_local_api::ops;

pub const FAMILY: Family = Family {
    homes: &[
        (ops::OUTBOX_DISCARD, Home::Kind("session.outbox")),
        (ops::OUTBOX_EDIT, Home::Kind("session.outbox")),
        (ops::OUTBOX_HOLD, Home::Called),
        (ops::OUTBOX_LIST, Home::Called),
        (ops::OUTBOX_MINE, Home::Quiet),
        (ops::OUTBOX_REMOVE, Home::Kind("session.outbox")),
        (ops::OUTBOX_RESEND, Home::Called),
    ],
    never_quiet: &[
        ops::OUTBOX_DISCARD,
        ops::OUTBOX_EDIT,
        ops::OUTBOX_HOLD,
        ops::OUTBOX_LIST,
        ops::OUTBOX_MINE,
        ops::OUTBOX_REMOVE,
        ops::OUTBOX_RESEND,
    ],
    reads: &[
        ops::OUTBOX_MINE,
    ],
    acts: &[
        ops::OUTBOX_DISCARD,
        ops::OUTBOX_EDIT,
        ops::OUTBOX_HOLD,
        ops::OUTBOX_REMOVE,
        ops::OUTBOX_RESEND,
    ],
    ..Family::NONE
};
