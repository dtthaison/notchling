use super::{Family, Home};
use notchling_local_api::ops;

pub const FAMILY: Family = Family {
    homes: &[
        (ops::SETTINGS_ASKED, Home::Called),
        (ops::SETTINGS_GET, Home::Quiet),
        (ops::SETTINGS_GET_ACTING, Home::Quiet),
        (ops::SETTINGS_LIST, Home::Quiet),
        (ops::SETTINGS_OPEN, Home::Called),
        (ops::SETTINGS_SET, Home::Kind("settings.agent")),
        (ops::SETTINGS_SET_ACTING, Home::Kind("switch.changed")),
        (ops::SETTINGS_SET_SWITCH, Home::Kind("switch.changed")),
        (ops::SETTINGS_SWITCHES, Home::Quiet),
    ],
    never_quiet: &[
        ops::SETTINGS_ASKED,
        ops::SETTINGS_GET,
        ops::SETTINGS_GET_ACTING,
        ops::SETTINGS_LIST,
        ops::SETTINGS_OPEN,
        ops::SETTINGS_SET,
        ops::SETTINGS_SET_ACTING,
        ops::SETTINGS_SET_SWITCH,
        ops::SETTINGS_SWITCHES,
    ],
    reads: &[
        ops::SETTINGS_ASKED,
        ops::SETTINGS_GET,
        ops::SETTINGS_GET_ACTING,
        ops::SETTINGS_LIST,
        ops::SETTINGS_SWITCHES,
    ],
    acts: &[
        ops::SETTINGS_OPEN,
        ops::SETTINGS_SET,
    ],
    ..Family::NONE
};
