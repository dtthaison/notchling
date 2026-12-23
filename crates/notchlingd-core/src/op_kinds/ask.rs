use super::{Family, Home};
use notchling_local_api::ops;

pub const FAMILY: Family = Family {
    homes: &[
        (ops::ASK_ANSWER, Home::Kind("session.ask")),
        (ops::ASK_DISMISS, Home::Kind("session.ask")),
        (ops::ASK_LIST, Home::Called),
        (ops::ASK_MINE, Home::Called),
        (ops::ASK_OPEN, Home::Kind("session.ask")),
        (ops::ASK_WAIT, Home::Called),
        (ops::ASK_WITHDRAW, Home::Kind("session.ask")),
    ],
    never_quiet: &[
        ops::ASK_ANSWER,
        ops::ASK_DISMISS,
        ops::ASK_LIST,
        ops::ASK_MINE,
        ops::ASK_OPEN,
        ops::ASK_WAIT,
        ops::ASK_WITHDRAW,
    ],
    reads: &[
        ops::ASK_MINE,
        ops::ASK_WAIT,
        ops::ASK_WITHDRAW,
    ],
    acts: &[
        ops::ASK_ANSWER,
        ops::ASK_OPEN,
    ],
    ..Family::NONE
};
