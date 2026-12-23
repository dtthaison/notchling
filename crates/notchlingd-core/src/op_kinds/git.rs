use super::{Family, Home};
use notchling_local_api::ops;

pub const FAMILY: Family = Family {
    homes: &[
        (ops::GIT_BRANCH_DIFF_FILE, Home::Quiet),
        (ops::GIT_BRANCH_DIFF_STAT, Home::Quiet),
        (ops::GIT_BRANCH_LIST, Home::Quiet),
        (ops::GIT_BRANCHES, Home::Quiet),
        (ops::GIT_DIFF, Home::Quiet),
        (ops::GIT_STATUS, Home::Quiet),
        (ops::GIT_WORKTREES, Home::Quiet),
    ],
    own_quiet: &[
        ops::GIT_BRANCH_DIFF_FILE,
        ops::GIT_BRANCH_DIFF_STAT,
        ops::GIT_BRANCH_LIST,
        ops::GIT_BRANCHES,
        ops::GIT_DIFF,
        ops::GIT_STATUS,
        ops::GIT_WORKTREES,
    ],
    ..Family::NONE
};
