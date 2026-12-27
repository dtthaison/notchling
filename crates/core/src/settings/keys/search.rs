use super::{choice, key, KeySpec, D, K};

const SEARCH_CATEGORIES: &[&str] = &[
    "sessions", "settings", "pages", "inbox", "actions", "activity", "vault", "machines",
];

pub const KEYS: &[KeySpec] = &[
    key("searchShortcut", K::String, D::Str("ctrl+alt+p"), false, "The global key that opens Search from any app: modifiers and a key joined by +, such as ctrl+alt+p, or off")
        .ask("Search shortcut", "The global key that opens Search from any app: modifiers and a key joined by +, such as ctrl+alt+p, or off", "it takes a key from every other app"),
    key("inboxShortcut", K::String, D::Str("ctrl+alt+i"), false, "The global key that opens the Inbox from any app: modifiers and a key joined by +, such as ctrl+alt+i, or off")
        .ask("Inbox shortcut", "The global key that opens the Inbox from any app: modifiers and a key joined by +, such as ctrl+alt+i, or off", "it takes a key from every other app"),
    choice("searchIndexRange", "all", &["14d", "30d", "all"], false, "How far back Search indexes sessions: the last 14 days, the last 30 days, or everything on disk. Agents are cut to 14 days whatever this says")
        .ask("Index sessions", "Changes how far back sessions are searched. A shorter range removes older sessions from search; a longer one indexes them in the background.", "it decides which of your sessions agents can find"),
    key("searchCategories", K::StringList, D::List(&["sessions", "settings", "pages", "inbox", "actions"]), false, "The kinds of things Search finds: sessions, settings, pages, inbox, actions, activity, vault, machines")
        .allowed(SEARCH_CATEGORIES)
        .ask("Search categories", "Turns a search category on or off. Off removes it from search and from the index, for agents too.", "off removes a category from the index, for agents too"),
    key("searchCategoryOrder", K::StringList, D::List(SEARCH_CATEGORIES), false, "The order Search groups its results in")
        .allowed(SEARCH_CATEGORIES)
        .free("Search category order", "The order Search groups its results in", "a display preference"),
    key("semanticSearch", K::Bool, D::Bool(false), false, "Search by meaning as well as by words, with models kept on this Mac")
        .ask("Semantic search", "Turns on search by meaning: indexes your sessions in the background (about 20 minutes the first time) and keeps the accent helper in memory (about 50 MB).", "it indexes every session in the background and keeps a model in memory"),
    key("semanticPaused", K::Bool, D::Bool(false), false, "Pause or resume indexing by meaning")
        .ask("Pause indexing by meaning", "Pauses or resumes indexing by meaning. While paused, new sessions are found by words only.", "while paused, new sessions are found by words only"),
    key("semanticModel", K::StringList, D::Empty, false, "The models downloaded for search by meaning")
        .never("Semantic search models", "The models downloaded for search by meaning", "only the app's Download button fetches models: 195 MB to about 1.1 GB"),
];
