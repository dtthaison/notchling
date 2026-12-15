use super::{Family, Home};
use notchling_local_api::ops;
use crate::cost_report_ops::COST_REPORT;
use crate::limits_ops::COST_SUMMARY;

pub const FAMILY: Family = Family {
    homes: &[
        (ops::COST_PROFILE_GET, Home::Called),
        (ops::COST_PROFILE_SET, Home::Called),
        (COST_REPORT, Home::Quiet),
        (ops::COST_REQUEST, Home::Kind("agent.consent")),
        (ops::COST_SETUP_APPLY, Home::Called),
        (ops::COST_SETUP_CHECK, Home::Called),
        (ops::COST_SETUP_PLAN, Home::Called),
        (ops::COST_SETUP_UNDO, Home::Called),
        (COST_SUMMARY, Home::Quiet),
    ],
    never_quiet: &[
        ops::COST_PROFILE_GET,
        ops::COST_PROFILE_SET,
        ops::COST_REQUEST,
        ops::COST_SETUP_APPLY,
        ops::COST_SETUP_CHECK,
        ops::COST_SETUP_PLAN,
        ops::COST_SETUP_UNDO,
    ],
    reads: &[
        ops::COST_PROFILE_GET,
        COST_REPORT,
        ops::COST_SETUP_CHECK,
        ops::COST_SETUP_PLAN,
        COST_SUMMARY,
    ],
    acts: &[
        ops::COST_REQUEST,
    ],
    ..Family::NONE
};
