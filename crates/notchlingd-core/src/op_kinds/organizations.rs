use super::{Family, Home};
use notchling_local_api::ops;

pub const FAMILY: Family = Family {
    homes: &[
        (ops::ORGANIZATIONS_COLOR_SET, Home::Called),
        (ops::ORGANIZATIONS_CREATE, Home::Called),
        (ops::ORGANIZATIONS_DELETE, Home::Called),
        (ops::ORGANIZATIONS_FOLDERS_PREVIEW, Home::Quiet),
        (ops::ORGANIZATIONS_FOLDERS_SET, Home::Called),
        (ops::ORGANIZATIONS_LIST, Home::Quiet),
        (ops::ORGANIZATIONS_MINE, Home::Quiet),
        (ops::ORGANIZATIONS_RENAME, Home::Called),
    ],
    reads_by_agents: &[
        ops::ORGANIZATIONS_MINE,
    ],
    own_quiet: &[
        ops::ORGANIZATIONS_FOLDERS_PREVIEW,
        ops::ORGANIZATIONS_LIST,
        ops::ORGANIZATIONS_MINE,
    ],
    never_quiet: &[
        ops::ORGANIZATIONS_COLOR_SET,
        ops::ORGANIZATIONS_CREATE,
        ops::ORGANIZATIONS_DELETE,
        ops::ORGANIZATIONS_FOLDERS_SET,
        ops::ORGANIZATIONS_RENAME,
    ],
    reads: &[
        ops::ORGANIZATIONS_MINE,
    ],
    ..Family::NONE
};
