use super::{choice, KeySpec};

pub const KEYS: &[KeySpec] = &[
    choice("clusterFailover", "off", &["off", "30m", "1h"], false, "Automatic Failover: how long the primary Mac can be unreachable before a Standby takes over its sessions (off, 30m or 1h). A mirror of the cluster's journaled value; the primary's journal wins")
        .ask("Automatic Failover", "When the primary Mac can't be reached for this long, a Standby takes over its sessions", "it changes what runs where"),
];
