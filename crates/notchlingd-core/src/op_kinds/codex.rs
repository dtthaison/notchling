use super::{Family, Home};
use notchling_local_api::ops;

pub const FAMILY: Family = Family {
    homes: &[
        (ops::CODEX_CHILDREN, Home::Quiet),
        (ops::CODEX_CHROME, Home::Called),
        (ops::CODEX_DELETE, Home::Called),
        (ops::CODEX_SEND, Home::Called),
        (ops::CODEX_STOP, Home::Called),
    ],
    own_quiet: &[
        ops::CODEX_CHILDREN,
    ],
    never_quiet: &[
        ops::CODEX_CHROME,
        ops::CODEX_DELETE,
        ops::CODEX_SEND,
        ops::CODEX_STOP,
    ],
    ..Family::NONE
};
