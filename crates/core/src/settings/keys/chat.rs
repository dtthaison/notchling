use super::{choice, key, KeySpec, D, K};

pub const KEYS: &[KeySpec] = &[
    key("chatClosedSessions", K::Dict, D::Empty, false, "Sessions closed in Chat: row id to time (seconds)")
        .never("Closed Chat sessions", "Sessions closed in Chat", "the app's own record"),
    key("chatUsedSessions", K::Dict, D::Empty, false, "Codex and Antigravity sessions used in Chat: row id to time (seconds)")
        .never("Used Chat sessions", "Codex and Antigravity sessions used in Chat", "the app's own record"),
    key("chatInspector", K::Bool, D::Bool(false), false, "The Details panel is open")
        .free("Details Panel open", "Show the Details Panel beside a conversation", "a display preference"),
    key("codexPicks", K::Json, D::None, false, "Model and effort picked per Codex session: row id to pick (JSON)")
        .never("Codex model picks", "The model and effort picked for each Codex session", "picked per session in Chat; it decides which model runs"),
    key("chatProjectFolders", K::StringList, D::Empty, false, "Recent folders for New Session (at most 30)")
        .never("Recent folders", "Recent folders New Session offers", "the app's own history of where sessions start"),
    key("newSessionChoice", K::String, D::None, false, "The account last picked in New Session")
        .never("New Session account", "The account New Session picked last", "it holds a raw account id and decides which login a new session runs under"),
    key("chatOpen", K::Bool, D::Bool(false), false, "The Chat window was open at quit")
        .never("Chat open at quit", "The Chat window was open at quit", "the app's own record"),
    key("chatSelection", K::String, D::None, false, "The session selected in Chat")
        .never("Selected session", "The session selected in Chat", "the app's own record"),
    key("chatWindowFrame", K::Json, D::None, false, "Chat window's last frame: display UUID, then place and size on that display (JSON)")
        .never("Chat window frame", "Where the Chat window sat last: the display and its place and size on it", "the app's own record"),
    key("chatPanels", K::Json, D::None, false, "Chat's Sidebar and Details Panel: width as a ratio of the window (absent: default), and whether each is hidden (JSON)")
        .never("Chat panel sizes", "How wide the Sidebar and the Details Panel are, and whether each is hidden", "the app's own record"),
    key("settingsSheet", K::Json, D::None, false, "The Settings sheet in Chat: width and height as a ratio of the Chat window, and its Sidebar width in points (absent: default) (JSON)")
        .never("Settings sheet size", "How big the Settings sheet in Chat is and how wide its Sidebar is", "the app's own record"),
    key("chatPageWidth", K::Double, D::Double(520.0), false, "Width of the page/file panel beside a conversation")
        .free("Page panel width", "Width in points of the page or file panel beside a conversation", "a display preference"),
    choice("chatHistory", "4mb", &["2mb", "4mb", "8mb", "16mb"], false, "How much of a conversation Chat loads: the newest 2, 4, 8 or 16 MB of its file")
        .free("Conversation history to load", "How much of a long conversation Chat loads: the newest 2, 4, 8 or 16 MB of its file", "a display and memory preference"),
    choice("keepFinishedSessions", "1d", &["1d", "7d", "30d"], false, "How long finished sessions stay in Chat's Done list and the notch's Completed tab: 1, 7 or 30 days")
        .free("Keep Finished Sessions", "How long finished sessions stay in Chat's Done list and the notch's Completed tab: 1, 7 or 30 days", "a display preference"),
    choice("appearance", "system", &["system", "light", "dark"], false, "How Notchling's windows look: System follows macOS, Light and Dark force it")
        .free("Appearance", "How Notchling's windows look: system follows macOS, light or dark forces it", "a display preference"),
];
