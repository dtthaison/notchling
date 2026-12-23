use super::{key, KeySpec, D, K};

pub const KEYS: &[KeySpec] = &[
    key("showInDock", K::Bool, D::Bool(true), false, "Show the Notchling icon in the Dock at all times; off shows it only while Chat or Settings is open")
        .free("Show in Dock", "Show the Notchling icon in the Dock at all times; off shows it only while Chat or Settings is open", "a display preference"),
];
