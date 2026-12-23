use super::{Family, Home};
use notchling_local_api::ops;

pub const FAMILY: Family = Family {
    homes: &[
        (ops::GITHUB_APP_CHECK, Home::Called),
        (ops::GITHUB_APP_CREATE, Home::Called),
        (ops::GITHUB_APP_CREATE_PASTE, Home::Called),
        (ops::GITHUB_APP_FLOW, Home::Called),
        (ops::GITHUB_APP_FORGET, Home::Called),
        (ops::GITHUB_APP_GET, Home::Quiet),
        (ops::GITHUB_APP_LINK, Home::Called),
        (ops::GITHUB_APP_REQUEST, Home::Called),
        (ops::GITHUB_ENABLE, Home::Called),
        (ops::GITHUB_ENABLE_APPLY, Home::Called),
        (ops::GITHUB_GRANTS, Home::Quiet),
        (ops::GITHUB_PERMISSIONS, Home::Quiet),
        (ops::GITHUB_POLL_NOW, Home::Called),
        (ops::GITHUB_REPOS, Home::Called),
    ],
    reads_by_agents: &[
        ops::GITHUB_APP_GET,
        ops::GITHUB_GRANTS,
        ops::GITHUB_PERMISSIONS,
    ],
    own_quiet: &[
        ops::GITHUB_APP_GET,
        ops::GITHUB_GRANTS,
        ops::GITHUB_PERMISSIONS,
    ],
    never_quiet: &[
        ops::GITHUB_APP_CHECK,
        ops::GITHUB_APP_CREATE,
        ops::GITHUB_APP_CREATE_PASTE,
        ops::GITHUB_APP_FLOW,
        ops::GITHUB_APP_FORGET,
        ops::GITHUB_APP_LINK,
        ops::GITHUB_APP_REQUEST,
        ops::GITHUB_ENABLE,
        ops::GITHUB_ENABLE_APPLY,
        ops::GITHUB_POLL_NOW,
        ops::GITHUB_REPOS,
    ],
    reads: &[
        ops::GITHUB_APP_GET,
        ops::GITHUB_GRANTS,
        ops::GITHUB_PERMISSIONS,
        ops::GITHUB_REPOS,
    ],
    acts: &[
        ops::GITHUB_APP_CHECK,
        ops::GITHUB_APP_REQUEST,
        ops::GITHUB_ENABLE,
        ops::GITHUB_POLL_NOW,
    ],
};
