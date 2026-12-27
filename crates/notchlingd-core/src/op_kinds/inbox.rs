use super::{Family, Home};
use notchling_local_api::ops;

pub const FAMILY: Family = Family {
    homes: &[
        (ops::INBOX_ANSWER, Home::Kind("inbox.closed")),
        (ops::INBOX_LIST, Home::Quiet),
        (ops::INBOX_MINE, Home::Quiet),
        (ops::INBOX_OPEN, Home::Called),
        (ops::INBOX_SEEN, Home::Called),
    ],
    reads_by_agents: &[
        ops::INBOX_MINE,
    ],
    own_quiet: &[
        ops::INBOX_MINE,
    ],
    never_quiet: &[
        ops::INBOX_ANSWER,
        ops::INBOX_LIST,
        ops::INBOX_OPEN,
        ops::INBOX_SEEN,
    ],
    reads: &[
        ops::INBOX_MINE,
    ],
    acts: &[
        ops::INBOX_OPEN,
    ],
};
