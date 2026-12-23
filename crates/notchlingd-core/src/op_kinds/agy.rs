use super::{Family, Home};
use notchling_local_api::ops;

pub const FAMILY: Family = Family {
    homes: &[
        (ops::AGY_CANCEL, Home::Called),
        (ops::AGY_CONVERSATION, Home::Quiet),
        (ops::AGY_HOOK, Home::Called),
        (ops::AGY_OPEN, Home::Called),
        (ops::AGY_PERMISSION, Home::Called),
        (ops::AGY_SEND, Home::Called),
        (ops::AGY_SESSIONS, Home::Quiet),
        (ops::AGY_SET_OPTION, Home::Called),
        (ops::AGY_SIDECAR_REPORT, Home::Called),
        (ops::AGY_SIDECAR_SETUP, Home::Called),
        (ops::AGY_SIDECAR_STATUS, Home::Quiet),
        (ops::AGY_SIDECAR_TAKE, Home::Called),
        (ops::AGY_STATE, Home::Quiet),
    ],
    never_quiet: &[
        ops::AGY_CANCEL,
        ops::AGY_CONVERSATION,
        ops::AGY_HOOK,
        ops::AGY_OPEN,
        ops::AGY_PERMISSION,
        ops::AGY_SEND,
        ops::AGY_SESSIONS,
        ops::AGY_SET_OPTION,
        ops::AGY_SIDECAR_REPORT,
        ops::AGY_SIDECAR_SETUP,
        ops::AGY_SIDECAR_TAKE,
        ops::AGY_STATE,
    ],
    reads: &[
        ops::AGY_SESSIONS,
    ],
    ..Family::NONE
};
