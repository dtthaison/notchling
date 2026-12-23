use super::{Family, Home};
use notchling_local_api::ops;

pub const FAMILY: Family = Family {
    homes: &[
        (ops::VAULT_ADMIN, Home::Kind("vault.secret_used")),
        (ops::VAULT_APPROVAL_ANSWER, Home::Kind("inbox.closed")),
        (ops::VAULT_FIND, Home::Quiet),
        (ops::VAULT_LIST, Home::Quiet),
        (ops::VAULT_OPEN, Home::Kind("vault.secret_used")),
        (ops::VAULT_PENDING, Home::Quiet),
        (ops::VAULT_REMOVE, Home::Kind("vault.entry_changed")),
        (ops::VAULT_REQUEST, Home::Kind("vault.secret_requested")),
        (ops::VAULT_REQUEST_CANCEL, Home::Kind("inbox.closed")),
        (ops::VAULT_SAVE, Home::Kind("vault.entry_changed")),
        (ops::VAULT_USE, Home::Kind("vault.secret_used")),
        (ops::VAULT_USES, Home::Quiet),
    ],
    reads_by_agents: &[
        ops::VAULT_USES,
    ],
    own_quiet: &[
        ops::VAULT_USES,
    ],
    never_quiet: &[
        ops::VAULT_ADMIN,
        ops::VAULT_APPROVAL_ANSWER,
        ops::VAULT_FIND,
        ops::VAULT_LIST,
        ops::VAULT_OPEN,
        ops::VAULT_PENDING,
        ops::VAULT_REMOVE,
        ops::VAULT_REQUEST,
        ops::VAULT_REQUEST_CANCEL,
        ops::VAULT_SAVE,
        ops::VAULT_USE,
    ],
    reads: &[
        ops::VAULT_FIND,
        ops::VAULT_USES,
    ],
    acts: &[
        ops::VAULT_OPEN,
        ops::VAULT_REQUEST,
        ops::VAULT_USE,
    ],
};
