use super::{key, KeySpec, D, K};

pub const KEYS: &[KeySpec] = &[
    key("whatsNewSeen", K::String, D::None, false, "The last version whose What's New was shown")
        .never("Last What's New seen", "The last version whose What's New was shown", "the app's own record"),
    key("showWhatsNew", K::Bool, D::Bool(true), false, "Show What's New once after an update")
        .free("Show What's New", "Show What's New once after an update", "a display preference"),
];
