use super::{Family, Home};
use notchling_local_api::ops;

pub const FAMILY: Family = Family {
    homes: &[
        (ops::SHELLS_MINE, Home::Quiet),
        (ops::SHELLS_STOP, Home::Called),
        (ops::SHELLS_STUCK, Home::Quiet),
    ],
    never_quiet: &[
        ops::SHELLS_MINE,
        ops::SHELLS_STOP,
        ops::SHELLS_STUCK,
    ],
    reads: &[
        ops::SHELLS_MINE,
        ops::SHELLS_STUCK,
    ],
    acts: &[
        ops::SHELLS_STOP,
    ],
    ..Family::NONE
};
