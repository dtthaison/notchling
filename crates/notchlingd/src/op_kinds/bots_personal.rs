use super::{Family, Home};
use notchling_local_api::ops;

pub const FAMILY: Family = Family {
    homes: &[
        (ops::BOTS_PERSONAL_INSTALL, Home::Called),
        (ops::BOTS_PERSONAL_INSTALL_REQUEST, Home::Called),
        (ops::BOTS_PERSONAL_LIST, Home::Quiet),
        (ops::BOTS_PERSONAL_PAUSE, Home::Called),
        (ops::BOTS_PERSONAL_REMOVE, Home::Called),
        (ops::BOTS_PERSONAL_RESUME, Home::Called),
        (ops::BOTS_PERSONAL_STOP, Home::Called),
    ],
    reads_by_agents: &[
        ops::BOTS_PERSONAL_LIST,
    ],
    own_quiet: &[
        ops::BOTS_PERSONAL_LIST,
    ],
    never_quiet: &[
        ops::BOTS_PERSONAL_INSTALL,
        ops::BOTS_PERSONAL_INSTALL_REQUEST,
        ops::BOTS_PERSONAL_PAUSE,
        ops::BOTS_PERSONAL_REMOVE,
        ops::BOTS_PERSONAL_RESUME,
        ops::BOTS_PERSONAL_STOP,
    ],
    reads: &[
        ops::BOTS_PERSONAL_LIST,
    ],
    acts: &[
        ops::BOTS_PERSONAL_INSTALL_REQUEST,
        ops::BOTS_PERSONAL_PAUSE,
        ops::BOTS_PERSONAL_REMOVE,
        ops::BOTS_PERSONAL_STOP,
    ],
    ..Family::NONE
};
