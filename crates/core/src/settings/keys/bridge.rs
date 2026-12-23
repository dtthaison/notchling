use super::{key, KeySpec, D, K};

pub const KEYS: &[KeySpec] = &[
    key("bridgeEnabled", K::Bool, D::Bool(false), false, "The phone bridge switch")
        .never("Phone Bridge (saved)", "The phone bridge switch as last saved", "a switch: only the user turns it on"),
    key("debugAccessCertsFile", K::String, D::None, false, "Debug builds: a file of Cloudflare Access certs (`-debugAccessCertsFile`)")
        .never("Access certificates file", "Debug builds: a file of Cloudflare Access certificates for the bridge", "security: it decides which certificates the bridge trusts"),
];
