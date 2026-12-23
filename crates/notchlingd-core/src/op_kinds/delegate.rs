use super::{Family, Home};
use notchling_local_api::ops;

pub const FAMILY: Family = Family {
    homes: &[
        (ops::DELEGATE_AGY_ACCOUNT, Home::Called),
        (ops::DELEGATE_AGY_DONE, Home::Called),
        (ops::DELEGATE_BEGIN, Home::Called),
        (ops::DELEGATE_CLAUDE_ACCOUNT, Home::Called),
        (ops::DELEGATE_CLAUDE_DONE, Home::Called),
        (ops::DELEGATE_CLAUDE_STARTED, Home::Called),
        (ops::DELEGATE_END, Home::Called),
        (ops::DELEGATE_ESCALATE, Home::Called),
        (ops::DELEGATE_FOLLOWUP, Home::Called),
        (ops::DELEGATE_QUOTA, Home::Called),
        (ops::DELEGATE_QUOTA_STATUS, Home::Quiet),
        (ops::DELEGATE_STATUS, Home::Quiet),
    ],
    reads_by_agents: &[
        ops::DELEGATE_QUOTA_STATUS,
        ops::DELEGATE_STATUS,
    ],
    own_quiet: &[
        ops::DELEGATE_QUOTA_STATUS,
        ops::DELEGATE_STATUS,
    ],
    never_quiet: &[
        ops::DELEGATE_AGY_ACCOUNT,
        ops::DELEGATE_AGY_DONE,
        ops::DELEGATE_BEGIN,
        ops::DELEGATE_CLAUDE_ACCOUNT,
        ops::DELEGATE_CLAUDE_DONE,
        ops::DELEGATE_CLAUDE_STARTED,
        ops::DELEGATE_END,
        ops::DELEGATE_ESCALATE,
        ops::DELEGATE_FOLLOWUP,
        ops::DELEGATE_QUOTA,
    ],
    reads: &[
        ops::DELEGATE_QUOTA_STATUS,
        ops::DELEGATE_STATUS,
    ],
    acts: &[
        ops::DELEGATE_AGY_ACCOUNT,
        ops::DELEGATE_AGY_DONE,
        ops::DELEGATE_BEGIN,
        ops::DELEGATE_CLAUDE_ACCOUNT,
        ops::DELEGATE_CLAUDE_DONE,
        ops::DELEGATE_CLAUDE_STARTED,
        ops::DELEGATE_END,
        ops::DELEGATE_ESCALATE,
        ops::DELEGATE_FOLLOWUP,
        ops::DELEGATE_QUOTA,
    ],
};
