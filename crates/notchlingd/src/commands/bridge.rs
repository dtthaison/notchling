use crate::commands::{read, row, Row, READ_EXITS};

pub const ROWS: &[Row] = &[
    row(
        "bridge status",
        "notchling bridge status [--json] [--socket <path>]",
        "whether the phone bridge is on, its ports and how many phones are connected; no fingerprint or pairing code",
        &[read("bridge.status")],
        "none",
        true,
        READ_EXITS,
        "notchling",
    ),
    row(
        "bridge devices",
        "notchling bridge devices [--json] [--socket <path>]",
        "the paired phones by a short tag, their kind (ios, android or other), when each paired and was last seen; never a name, token or address",
        &[read("bridge.devices")],
        "none",
        true,
        READ_EXITS,
        "notchling",
    ),
    row(
        "bridge tunnel",
        "notchling bridge tunnel [--json] [--socket <path>]",
        "whether the bridge's tunnel is on, set up, listening and connected, and its last connection; no hostname",
        &[read("bridge.tunnel.status")],
        "none",
        true,
        READ_EXITS,
        "notchling",
    ),
];
