use super::{Family, Home};
use notchling_local_api::ops;

pub const FAMILY: Family = Family {
    homes: &[
        (ops::ACCOUNTS_ADD_BEGIN, Home::Called),
        (ops::ACCOUNTS_ADD_FINISH, Home::Kind("account.login")),
        (ops::ACCOUNTS_LIST, Home::Quiet),
        (ops::ACCOUNTS_LOGIN, Home::Called),
        (ops::ACCOUNTS_MOVE_ALL, Home::Kind("account.switched")),
        (ops::ACCOUNTS_REMOVE, Home::Kind("account.login")),
        (ops::ACCOUNTS_REQUEST, Home::Kind("agent.consent")),
        (ops::ACCOUNTS_RESULT, Home::Called),
        (ops::ACCOUNTS_SUMMARY, Home::Quiet),
        (ops::ACCOUNTS_SWITCH, Home::Kind("account.switched")),
    ],
    reads_by_agents: &[
        ops::ACCOUNTS_SUMMARY,
    ],
    own_quiet: &[
        ops::ACCOUNTS_SUMMARY,
    ],
    never_quiet: &[
        ops::ACCOUNTS_ADD_BEGIN,
        ops::ACCOUNTS_ADD_FINISH,
        ops::ACCOUNTS_LOGIN,
        ops::ACCOUNTS_MOVE_ALL,
        ops::ACCOUNTS_REMOVE,
        ops::ACCOUNTS_REQUEST,
        ops::ACCOUNTS_RESULT,
        ops::ACCOUNTS_SWITCH,
    ],
    reads: &[
        ops::ACCOUNTS_SUMMARY,
    ],
    acts: &[
        ops::ACCOUNTS_REQUEST,
    ],
};
