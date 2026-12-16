use super::{Family, Home};
use notchling_local_api::ops;

pub const FAMILY: Family = Family {
    homes: &[
        (ops::INSTALL_APPLY, Home::Kind("install.hook")),
        (ops::INSTALL_PLAN, Home::Quiet),
        (ops::INSTALL_REMOVE, Home::Kind("install.hook")),
        (ops::INSTALL_REQUEST, Home::Kind("agent.consent")),
    ],
    never_quiet: &[
        ops::INSTALL_APPLY,
        ops::INSTALL_PLAN,
        ops::INSTALL_REMOVE,
        ops::INSTALL_REQUEST,
    ],
    reads: &[
        ops::INSTALL_PLAN,
    ],
    acts: &[
        ops::INSTALL_REQUEST,
    ],
    ..Family::NONE
};
