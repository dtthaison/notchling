use super::{choice, key, KeySpec, D, K};

pub const KEYS: &[KeySpec] = &[
    choice("antigravityChannel", "acp", &["acp", "app", "remote", "sidecar"], false, "How Notchling talks to Antigravity: acp runs the agy command line and sends for you, app opens the Antigravity app with the message as a draft you send there, remote opens the conversation in Antigravity Remote Control in the browser, sidecar drives the Antigravity app through its sidecar and hooks")
        .ask("Antigravity channel", "How Notchling talks to Antigravity: through the agy command line (acp), by opening the Antigravity app with your message as a draft (app), or by opening the conversation in Remote Control in the browser (remote), or through the Antigravity app's sidecar and hooks (sidecar)", "it decides whether Notchling runs agy and sends text for you"),
    choice("antigravityRemoteIn", "panel", &["panel", "browser"], false, "Where Antigravity Remote Control opens: panel is Chat's right-hand panel, browser is the default browser")
        .free("Open Remote Control in", "Where Antigravity Remote Control opens: Chat's right-hand panel, or the default browser", "a display preference"),
    key("codexNetwork", K::Bool, D::Bool(true), true, "Open the network in Codex turns (Allow Network in Codex Turns)")
        .never("Allow network in Codex turns", "Codex turns and delegated Codex jobs may use the network", "a sandbox permission: an agent could open the network to its own delegated jobs"),
    key("codexUseChrome", K::Bool, D::Bool(false), false, "Start Codex sessions with a Chrome DevTools MCP server (`-c mcp_servers.notchling_chrome`); New Session's Use Chrome starts from it")
        .ask("Codex uses Chrome", "Start new Codex turns with a Chrome DevTools server, so they can drive a Chrome window", "it lets a session drive a Chrome window and the pages it opens")
        .needs("codexNetwork"),
    key("migratedFromAwake", K::Bool, D::Bool(false), false, "The Awake migration already ran")
        .never("Awake migration done", "The Awake migration already ran", "the app's own record"),
];
