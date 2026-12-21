use super::agents::Access;
use serde_json::{json, Value};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Bool,
    Int,
    Double,
    String,
    StringList,
    Dict,
    Json,
    Any,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Fallback {
    None,
    Bool(bool),
    Int(i64),
    Double(f64),
    Str(&'static str),
    List(&'static [&'static str]),
    Empty,
}

#[derive(Clone, Copy, Debug)]
pub struct KeySpec {
    pub name: &'static str,
    pub kind: Kind,
    pub default: Fallback,
    pub allowed: &'static [&'static str],
    pub from_awake: bool,
    pub doc: &'static str,
    pub range: Option<(i64, i64)>,
    pub access: Access,
    pub title: &'static str,
    pub about: &'static str,
    pub why: &'static str,
    pub needs: &'static str,
}

impl KeySpec {
    pub fn default_value(&self) -> Option<Value> {
        match (self.default, self.kind) {
            (Fallback::None, _) => None,
            (Fallback::Bool(b), _) => Some(json!(b)),
            (Fallback::Int(n), _) => Some(json!(n)),
            (Fallback::Double(n), _) => Some(json!(n)),
            (Fallback::Str(s), _) => Some(json!(s)),
            (Fallback::List(items), _) => Some(json!(items)),
            (Fallback::Empty, Kind::StringList) => Some(json!([])),
            (Fallback::Empty, _) => Some(json!({})),
        }
    }
}

impl KeySpec {
    pub fn normalize(&self, value: Value) -> Value {
        let Some((low, high)) = self.range else {
            return value;
        };
        if let Some(n) = value.as_i64() {
            json!(n.clamp(low, high))
        } else if value.is_u64() {
            json!(high)
        } else {
            value
        }
    }

    pub fn accepts(&self, value: &Value) -> bool {
        match self.kind {
            Kind::Bool => value.is_boolean(),
            Kind::Int => value.is_i64() || value.is_u64(),
            Kind::Double => value.is_number(),
            Kind::String => value
                .as_str()
                .is_some_and(|s| self.allowed.is_empty() || self.allowed.contains(&s)),
            Kind::StringList => value.as_array().is_some_and(|a| {
                a.iter().all(Value::is_string)
                    && (self.allowed.is_empty()
                        || (a
                            .iter()
                            .all(|v| v.as_str().is_some_and(|s| self.allowed.contains(&s)))
                            && a.iter().enumerate().all(|(i, v)| !a[..i].contains(v))))
            }),
            Kind::Dict => value.is_object(),
            Kind::Json => !value.is_null(),
            Kind::Any => true,
        }
    }
}

const fn key(
    name: &'static str,
    kind: Kind,
    default: Fallback,
    from_awake: bool,
    doc: &'static str,
) -> KeySpec {
    KeySpec {
        name,
        kind,
        default,
        allowed: &[],
        from_awake,
        doc,
        range: None,
        access: Access::Unset,
        title: "",
        about: "",
        why: "",
        needs: "",
    }
}

impl KeySpec {
    const fn allowed(mut self, allowed: &'static [&'static str]) -> KeySpec {
        self.allowed = allowed;
        self
    }

    const fn needs(mut self, other: &'static str) -> KeySpec {
        self.needs = other;
        self
    }

    const fn ranged(mut self, low: i64, high: i64) -> KeySpec {
        self.range = Some((low, high));
        self
    }

    const fn class(
        mut self,
        access: Access,
        title: &'static str,
        about: &'static str,
        why: &'static str,
    ) -> KeySpec {
        self.access = access;
        self.title = title;
        self.about = about;
        self.why = why;
        self
    }

    pub const fn free(
        self,
        title: &'static str,
        about: &'static str,
        why: &'static str,
    ) -> KeySpec {
        self.class(Access::Free, title, about, why)
    }

    pub const fn ask(self, title: &'static str, about: &'static str, why: &'static str) -> KeySpec {
        self.class(Access::Ask, title, about, why)
    }

    pub const fn never(
        self,
        title: &'static str,
        about: &'static str,
        why: &'static str,
    ) -> KeySpec {
        self.class(Access::Never, title, about, why)
    }
}

const fn choice(
    name: &'static str,
    default: &'static str,
    allowed: &'static [&'static str],
    from_awake: bool,
    doc: &'static str,
) -> KeySpec {
    KeySpec {
        name,
        kind: Kind::String,
        default: Fallback::Str(default),
        allowed,
        from_awake,
        doc,
        range: None,
        access: Access::Unset,
        title: "",
        about: "",
        why: "",
        needs: "",
    }
}

const SEARCH_CATEGORIES: &[&str] = &[
    "sessions", "settings", "pages", "inbox", "actions", "activity", "vault", "machines",
];

use Fallback as D;
use Kind as K;

pub const SKILLS_AUTO_UPDATE: &str = "skillsAutoUpdate";
pub const DELEGATE_CODEX: &str = "delegateCodex";
pub const DELEGATE_AGY: &str = "delegateAgy";
pub const DELEGATE_CLAUDE: &str = "delegateClaude";
pub const DELEGATE_AGENT: &str = "delegateAgent";
pub const DELEGATE_CLAUDE_ACCOUNTS: &str = "delegateClaudeAccounts";
pub const DELEGATE_CODEX_ACCOUNTS: &str = "delegateCodexAccounts";
pub const DELEGATE_AGY_ACCOUNTS: &str = "delegateAgyAccounts";
pub const DISK_MIN_FREE_FOR_WRITE: &str = "diskMinFreeForWriteGb";
pub const DISK_WARN_FREE: &str = "diskWarnFreeGb";
pub const DISK_PAUSE_FREE: &str = "diskPauseFreeGb";
pub const DISK_MAX_BUILD_FOLDERS: &str = "diskMaxBuildFolders";
pub const CARGO_JOBS_AT_ONCE: &str = "cargoJobsAtOnce";
pub const DELEGATE_KEYS: [&str; 3] = [DELEGATE_CODEX, DELEGATE_AGY, DELEGATE_CLAUDE];

pub fn frees_when_off(name: &str, value: &Value) -> bool {
    DELEGATE_KEYS.contains(&name) && value.as_bool() == Some(false)
}

pub const KEYS: &[KeySpec] = &[
    choice("mode", "off", &["off", "on", "whileWorking"], true, "Keep Mac Awake: off, always on, or while an agent works")
        .free("Keep Mac awake", "Keep the Mac awake: off, on, or while agents work", "a preference of this Mac; it gives an agent nothing"),
    key("active", K::Bool, D::Bool(false), true, "Awake v1's on/off flag; read only when `mode` is unset, so the migration folds it into `mode`")
        .never("Keep awake (old)", "The first Awake version's on and off flag, folded into Keep Mac awake", "kept only for the migration"),
    key("keepDisplayOn", K::Bool, D::Bool(false), true, "Keep the display on too, not only the system")
        .free("Keep display on", "Keep the display on too while the Mac stays awake", "a display preference"),
    key("continueAfterSleep", K::Bool, D::Bool(true), true, "Resume background sessions after the Mac wakes (WakeResumer)")
        .ask("Continue agents after sleep", "When the Mac wakes, tell background agents whose reply sleep cut off to continue", "it types into sessions, so it changes what runs"),
    key("hideNotch", K::Bool, D::Bool(false), true, "Hide the notch (the menu's Show Notch is its inverse)")
        .free("Hide the notch", "Hide the agents in the notch (Settings shows it as Show agents in the notch)", "a display preference"),
    key("answerFromNotch", K::Bool, D::Bool(true), true, "Answer questions and permissions from the notch; first launch turns it on")
        .ask("Answer prompts from the notch", "Answer questions and permission prompts from the notch", "it changes where permission prompts are answered"),
    key("keepPages", K::Bool, D::Bool(true), true, "Keep local copies of published artifacts (the page hook)")
        .ask("Keep local copies of artifacts", "Keep a local copy of every page published with the Artifact tool", "it changes what Claude Code's hook does on every publish"),
    key("claudeUseChrome", K::Bool, D::Bool(false), false, "Start Claude Code sessions with Claude in Chrome turned on (`--chrome`); New Session's Use Chrome starts from it")
        .ask("Use Chrome", "Start new Claude Code sessions with Claude in Chrome turned on, so they can use your Chrome and its sign-ins", "it lets a session drive the user's real Chrome with their sign-ins"),
    key("showPet", K::Bool, D::Bool(true), true, "The animated pet in the notch")
        .free("Animate pet", "Show the animated pet in the notch", "a display preference"),
    key("replyFromNotch", K::Bool, D::Bool(true), true, "A reply box in the notch")
        .free("Reply from the notch", "Show a reply box for background agents in the notch", "a display preference"),
    key("showLastReply", K::Bool, D::Bool(true), true, "Show the last reply in the notch")
        .free("Show the last reply", "Show an agent's last reply when peeking at the notch", "a display preference"),
    key("askedAccessibility", K::Bool, D::Bool(false), true, "The Accessibility prompt was shown once (TabPerch)")
        .never("Accessibility asked", "The Accessibility prompt was shown once", "the app's own record"),
    choice("notchWidth", "medium", &["small", "medium", "large"], true, "Width of the notch's panel")
        .free("Notch width", "Width of the notch's panel: small, medium or large", "a display preference"),
    choice("attentionLevel", "normal", &["calm", "normal", "urgent"], false, "How hard Notchling tries to reach you when an agent is stopped")
        .free("Attention", "How hard Notchling tries to reach you when an agent is stopped: calm, normal or urgent", "a display preference"),
    key("dismissed", K::Dict, D::Empty, true, "Done rows cleared in the notch: agent id to time (seconds)")
        .never("Cleared notch rows", "Done rows cleared from the notch", "the app's own record"),
    key("hiddenAgents", K::Dict, D::Empty, true, "Agents hidden in the notch: agent id to the group they were hidden in")
        .never("Hidden notch agents", "Agents hidden in the notch", "an agent could hide its own row"),
    key("accounts", K::Json, D::None, true, "Saved Claude Code accounts (JSON of AccountStore's list)")
        .never("Claude Code accounts", "The saved Claude Code accounts", "logins: only the Accounts window changes them"),
    key("untrackedCostAccount", K::Any, D::None, true, "Only in the migration list; nothing in the code reads it")
        .never("Untracked cost account", "An old key nothing reads", "kept only for the migration"),
    key("antigravityAccounts", K::Json, D::None, true, "Saved Antigravity accounts (JSON)")
        .never("Antigravity accounts", "The saved Antigravity accounts", "logins: only the Accounts window changes them"),
    key("claudeDesktopAccounts", K::StringList, D::Empty, true, "Claude Desktop accounts signed in once (account UUIDs)")
        .never("Claude Desktop accounts", "Claude Desktop accounts signed in once", "logins: only the Accounts window changes them"),
    key("codexAccounts", K::Json, D::None, true, "Saved Codex accounts (JSON)")
        .never("Codex accounts", "The saved Codex accounts", "logins: only the Accounts window changes them"),
    choice("limitMode", "notifyAndSwitch", &["off", "notify", "notifyAndSwitch"], true, "Claude Code limit watching")
        .ask("Claude Code limit", "When the Claude Code account in use nears its limit: off, notify, or notify and switch", "Notify and Switch moves sessions to another login"),
    key("limitSwitchAt", K::Int, D::Int(95), true, "Percent at which a limit switch happens (reads stay in 80 to 99)").ranged(80, 99)
        .ask("Switch at", "The percent of a limit at which Notify and Switch moves to another account, 80 to 99", "it decides when logins switch"),
    choice("codexLimitMode", "notify", &["off", "notify", "notifyAndSwitch"], true, "Codex limit watching")
        .ask("Codex limit", "When the Codex account in use nears its limit: off, notify, or notify and switch", "Notify and Switch moves to another login"),
    choice("antigravityLimitMode", "notify", &["off", "notify", "notifyAndSwitch"], true, "Antigravity limit watching")
        .ask("Antigravity limit", "When the Antigravity account in use nears its limit: off, notify, or notify and switch", "Notify and Switch moves to another login"),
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
    key("checkForUpdates", K::Bool, D::Bool(true), false, "Look for a newer Notchling release when the app starts and once a day; NOTCHLING_RELEASES=off turns it off whatever this says")
        .ask("Check for updates", "Look for a newer Notchling release when the app starts and once a day, and say so in the menu bar and in About", "it makes the app contact github.com on its own"),
    key("downloadUpdatesAutomatically", K::Bool, D::Bool(true), false, "Download a newer Notchling release as soon as a check finds it, so Update installs it in one click; installing always waits for the user")
        .ask("Download updates automatically", "Download a newer Notchling release in the background as soon as one is found, so Update installs it in one click", "it makes the app download releases on its own"),
    key("skillsAutoUpdate", K::Bool, D::Bool(true), false, "Keep Notchling’s installed skills and hook entries up to date when a new build starts")
        .ask("Keep Notchling's skills up to date", "Updates unchanged skills and hook entries when a new build starts and Install is on", "it lets Notchling write to agent configuration on its own"),
    key("delegateCodex", K::Bool, D::Bool(true), false, "Let agents hand jobs to Codex with notchling delegate; off refuses new jobs and never stops one already running")
        .ask("Delegate to Codex", "Let agents hand jobs to Codex; off keeps Codex free for your own work", "it lets agents start Codex jobs on your plan"),
    key("delegateAgy", K::Bool, D::Bool(true), false, "Let agents hand jobs to Antigravity CLI with notchling delegate; off refuses new jobs and never stops one already running")
        .ask("Delegate to Antigravity", "Let agents hand jobs to Antigravity CLI; off keeps it free for your own work", "it lets agents start Antigravity jobs on your plan"),
    key("delegateAgent", K::Bool, D::Bool(true), false, "Let agents hand jobs to Notchling Agent with notchling delegate agent; off refuses new jobs and never stops one already running")
        .ask("Delegate to Notchling Agent", "Let agents hand jobs to Notchling Agent; off keeps your endpoints free for your own work", "it lets agents start jobs on your Agent endpoints"),
    key("delegateClaude", K::Bool, D::Bool(true), false, "Let agents hand jobs to Claude Code; off refuses new jobs and never stops one already running")
        .ask("Delegate to Claude", "Let agents hand jobs to Claude Code; off keeps it free for your own work", "it lets agents start Claude Code jobs on your plan"),
    key("delegateClaudeAccounts", K::StringList, D::Empty, false, "Claude accounts agents may use for delegated work with notchling delegate claude, by account id; the list is also the order auto tries them in")
        .never("Claude accounts for delegated work", "Which Claude accounts agents may run delegated jobs on, in the order to try them", "only the user lets an account's plan be spent; turn it on in Settings → Delegation"),
    key("delegateCodexAccounts", K::StringList, D::Empty, false, "Codex accounts agents may use for delegated work with notchling delegate codex, by account id; empty means every account")
        .never("Codex accounts for delegated work", "Which Codex accounts agents may run delegated jobs on; none listed means all of them", "only the user lets an account's plan be spent; turn it on in Settings → Delegation"),
    key("delegateAgyAccounts", K::StringList, D::Empty, false, "Antigravity accounts agents may use for delegated work with notchling delegate agy, by account id; empty means every account")
        .never("Antigravity accounts for delegated work", "Which Antigravity accounts agents may run delegated jobs on; none listed means all of them", "only the user lets an account's plan be spent; turn it on in Settings → Delegation"),
    key("agentShareClaudeSkills", K::Bool, D::Bool(true), false, "Let Notchling Agent load the skills in ~/.claude/skills beside its own; off keeps it to its own skills and the folder's")
        .ask("Share Claude Code skills", "Let Notchling Agent use the skills in ~/.claude/skills as well as its own", "it lets text from your Claude Code skills steer Notchling Agent"),
    key("agentDefaultEndpoint", K::String, D::None, false, "The saved Notchling Agent endpoint a session uses when none is named; empty means none")
        .ask("Default Endpoint", "The saved endpoint a Notchling Agent session uses when none is named", "it decides which server receives your prompts and files"),
    choice("agentDefaultMode", "ask", &["plan", "ask", "edits", "auto"], false, "The mode a Notchling Agent session starts in when none is named: plan, ask, edits or auto (a reviewer model decides calls that would ask); never full")
        .ask("Default Mode", "The mode a Notchling Agent session starts in when none is named: Plan, Ask, Edits or Auto, where a reviewer model decides calls that would ask", "it decides how often a session asks before it changes anything"),
    key("agentAutoReviewer", K::String, D::Str("read"), false, "The model that reviews calls Notchling Agent's Auto mode would otherwise ask about: read for the read role of the Cost Profile and Delegation pool, or one model a saved endpoint serves, run on the session's own endpoint; the --reviewer-endpoint and --reviewer-model flags win")
        .ask("Auto Mode Reviewer", "The model that decides the calls Auto mode would ask about: the read role of the Cost Profile and Delegation pool, or one model a saved endpoint serves, run on the session's own endpoint", "it decides which model sees your tool calls and approves them in your place"),
    key("agentIdleMinutes", K::Int, D::Int(10), false, "Minutes a Notchling Agent session may sit idle before its host closes (1 to 120); a closed session resumes on its next message")
        .ranged(1, 120)
        .free("Keep Idle Sessions For", "Minutes an idle Notchling Agent session stays open before it closes, 1 to 120", "a memory preference"),
    key("githubPollMinutes", K::Int, D::Int(5), false, "Minutes between checks of GitHub for new and changed issues of followed projects (2 to 60)")
        .ranged(2, 60)
        .free("Check GitHub Every", "Minutes between checks of GitHub for new and changed issues of followed projects, 2 to 60", "a rate preference inside GitHub's own limits"),
    key("diskMinFreeForWriteGb", K::Int, D::Int(40), false, "Free space in GB a delegated job that may edit files needs on its folder's disk to start (1 to 1000); under it notchling delegate --write refuses with busy")
        .ranged(1, 1000)
        .ask("Free Space to Start Builders", "Free space in GB a delegated job that may edit files needs on its folder's disk before it starts, 1 to 1000", "a lower value lets agents start builds that can fill the disk"),
    key("diskWarnFreeGb", K::Int, D::Int(30), false, "Free space in GB on the data disk under which the Inbox warns (1 to 1000); the warning clears above it")
        .ranged(1, 1000)
        .free("Warn When Free Space Is Under", "Free space in GB on the data disk under which the Inbox warns, 1 to 1000", "a notification preference"),
    key("diskPauseFreeGb", K::Int, D::Int(10), false, "Free space in GB on the data disk under which running delegated jobs that may edit files are paused (1 to 1000); they resume above the start threshold or when you press Resume in the Inbox")
        .ranged(1, 1000)
        .ask("Pause Jobs When Free Space Is Under", "Free space in GB on the data disk under which running jobs that may edit files are paused, 1 to 1000", "a lower value lets jobs fill the disk before they pause"),
    key("diskMaxBuildFolders", K::Int, D::Int(5), false, "How many build folders of delegated jobs may exist at once (1 to 50); a new builder first cleans the oldest folder whose worktree is gone or merged, and waits when there is none")
        .ranged(1, 50)
        .ask("Build Folders at Once", "How many build folders of delegated jobs may exist at once, 1 to 50; a new builder waits when all are in use", "a higher value lets builders fill the disk with build folders"),
    key("cargoJobsAtOnce", K::Int, D::Int(1), false, "How many check runs with a cargo step run at once on this Mac, across all projects and worktrees (1 to 4); the rest wait in line")
        .ranged(1, 4)
        .free("Cargo Jobs at Once", "How many check runs with a cargo step run at once on this Mac, 1 to 4; the rest wait in line", "a pace preference for this Mac's own builds"),
    key("showInDock", K::Bool, D::Bool(true), false, "Show the Notchling icon in the Dock at all times; off shows it only while Chat or Settings is open")
        .free("Show in Dock", "Show the Notchling icon in the Dock at all times; off shows it only while Chat or Settings is open", "a display preference"),
    key("searchShortcut", K::String, D::Str("ctrl+alt+p"), false, "The global key that opens Search from any app: modifiers and a key joined by +, such as ctrl+alt+p, or off")
        .ask("Search shortcut", "The global key that opens Search from any app: modifiers and a key joined by +, such as ctrl+alt+p, or off", "it takes a key from every other app"),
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
    choice("clusterFailover", "off", &["off", "30m", "1h"], false, "Automatic Failover: how long the primary Mac can be unreachable before a Standby takes over its sessions (off, 30m or 1h). A mirror of the cluster's journaled value; the primary's journal wins")
        .ask("Automatic Failover", "When the primary Mac can't be reached for this long, a Standby takes over its sessions", "it changes what runs where"),
    choice("costPreset", "balanced", &["saver", "balanced", "quality"], false, "The Cost Profile's starting point: which model and effort each kind of work gets in Claude Code, Codex and Antigravity")
        .ask("Cost Profile preset", "Which starting point the Cost Profile uses for models and effort per kind of work: saver, balanced or quality", "it decides which models agents are told to use and what Set Up writes"),
    key("costPicks", K::String, D::Str(""), false, "The Cost Profile's own picks on top of its preset: role.tool=model effort, joined by semicolons, such as code.claude=sonnet high")
        .ask("Cost Profile picks", "The model and effort picked for single kinds of work on top of the preset, as role.tool=model effort joined by semicolons", "it decides which models agents are told to use"),
    key("costClaude", K::Bool, D::Bool(true), false, "The Cost Profile covers Claude Code")
        .ask("Cost Profile for Claude Code", "Let the Cost Profile set up Claude Code", "it decides which files Set Up writes in Claude Code's folder"),
    key("costCodex", K::Bool, D::Bool(true), false, "The Cost Profile covers Codex")
        .ask("Cost Profile for Codex", "Let the Cost Profile set up Codex", "it decides which files Set Up writes in Codex's folder"),
    key("costAgy", K::Bool, D::Bool(true), false, "The Cost Profile covers Antigravity")
        .ask("Cost Profile for Antigravity", "Let the Cost Profile set up Antigravity", "it decides which files Set Up writes in Antigravity's folder"),
    choice("costGuard", "log", &["log", "off", "block"], false, "Claude Code cost guard level. Log records findings, off disables the guard, and block also denies calls with a block finding")
        .never("Cost Profile guard", "Claude Code cost guard level (log, off or block)", "only the user can loosen the guard in Settings > Models & Costs in the app. An agent can ask to turn on Block"),
    key("costProfileApp", K::Json, D::None, false, "The Cost Profile's guard levels, habit edits and rules imported from the user's own files (JSON)")
        .never("Cost Profile (app only)", "Guard levels, habit edits and the lines imported from your own rule files", "free text from the user's files and guard levels: only the app changes them"),
    key("vaultReminderSent", K::Dict, D::Empty, false, "Vault expiry reminders already sent: secret to days")
        .never("Vault reminders sent", "Expiry reminders the vault already sent", "the vault's own record"),
    key("bridgeEnabled", K::Bool, D::Bool(false), false, "The phone bridge switch")
        .never("Phone Bridge (saved)", "The phone bridge switch as last saved", "a switch: only the user turns it on"),
    key("debugAccessCertsFile", K::String, D::None, false, "Debug builds: a file of Cloudflare Access certs (`-debugAccessCertsFile`)")
        .never("Access certificates file", "Debug builds: a file of Cloudflare Access certificates for the bridge", "security: it decides which certificates the bridge trusts"),
    key("whatsNewSeen", K::String, D::None, false, "The last version whose What's New was shown")
        .never("Last What's New seen", "The last version whose What's New was shown", "the app's own record"),
    key("showWhatsNew", K::Bool, D::Bool(true), false, "Show What's New once after an update")
        .free("Show What's New", "Show What's New once after an update", "a display preference"),
];

pub fn spec(name: &str) -> Option<&'static KeySpec> {
    KEYS.iter().find(|k| k.name == name)
}

pub fn awake_keys() -> impl Iterator<Item = &'static KeySpec> {
    KEYS.iter().filter(|k| k.from_awake)
}

#[cfg(test)]
#[path = "keys_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "keys_search_tests.rs"]
mod search_tests;

#[cfg(test)]
#[path = "keys_semantic_tests.rs"]
mod semantic_tests;
