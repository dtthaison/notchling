#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Group {
    Sessions,
    Conversation,
    Subagents,
    Signals,
    Turns,
    AccountsAndUsage,
    Delegation,
    Setup,
    Versions,
    Search,
    Surfaces,
}

impl Group {
    pub const ALL: [Group; 11] = [
        Group::Sessions,
        Group::Conversation,
        Group::Subagents,
        Group::Signals,
        Group::Turns,
        Group::AccountsAndUsage,
        Group::Delegation,
        Group::Setup,
        Group::Versions,
        Group::Search,
        Group::Surfaces,
    ];

    pub fn title(self) -> &'static str {
        match self {
            Group::Sessions => "Sessions",
            Group::Conversation => "Conversation",
            Group::Subagents => "Subagents",
            Group::Signals => "Signals",
            Group::Turns => "Turns",
            Group::AccountsAndUsage => "Accounts and usage",
            Group::Delegation => "Delegation",
            Group::Setup => "Setup",
            Group::Versions => "Versions",
            Group::Search => "Search",
            Group::Surfaces => "Surfaces",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Capability {
    SessionList,
    SessionStatus,
    SessionNew,
    SessionStop,
    SessionRemove,
    SessionResume,
    SessionMove,
    SessionCopyId,
    SessionClose,
    SessionCloseAll,
    SessionReload,
    SessionChrome,
    SessionOpenFolder,
    SessionReveal,
    SessionRename,
    SessionFork,
    SessionContinue,
    SessionMcpAdd,
    FolderTrust,
    ConversationRead,
    ConversationFollow,
    ConversationContext,
    SubagentList,
    SubagentStatus,
    SubagentGlance,
    SubagentOpen,
    SubagentStop,
    SignalTurnFinished,
    SignalSubagentFinished,
    SignalNeedsYou,
    TurnSend,
    TurnHold,
    TurnTakeBack,
    TurnInterrupt,
    TurnOptions,
    PromptQuestion,
    PromptPermission,
    CommandSlash,
    AccountSwitch,
    AccountLanes,
    UsageLimits,
    UsageCost,
    CatalogModels,
    DelegateTarget,
    DelegateCaller,
    SetupRules,
    SetupSkills,
    SetupHooks,
    VersionDetect,
    VersionUpdate,
    SearchText,
    AccountManage,
    SessionRowAccount,
    SessionNewApp,
    SessionNewAgent,
    PhoneReply,
    TurnGate,
    SessionHistory,
    ConversationVisualize,
    TurnSuggestedReply,
    ClusterLogin,
}

impl Capability {
    pub const PREVIEW_GATE: [Capability; 4] = [
        Capability::SessionNew,
        Capability::TurnSend,
        Capability::SessionRemove,
        Capability::AccountManage,
    ];

    pub const ALL: [Capability; 61] = [
        Capability::SessionList,
        Capability::SessionStatus,
        Capability::SessionNew,
        Capability::SessionStop,
        Capability::SessionRemove,
        Capability::SessionResume,
        Capability::SessionMove,
        Capability::SessionCopyId,
        Capability::SessionClose,
        Capability::SessionCloseAll,
        Capability::SessionReload,
        Capability::SessionChrome,
        Capability::SessionOpenFolder,
        Capability::SessionReveal,
        Capability::SessionRename,
        Capability::SessionFork,
        Capability::SessionContinue,
        Capability::SessionMcpAdd,
        Capability::FolderTrust,
        Capability::SessionHistory,
        Capability::ConversationRead,
        Capability::ConversationFollow,
        Capability::ConversationContext,
        Capability::ConversationVisualize,
        Capability::SubagentList,
        Capability::SubagentStatus,
        Capability::SubagentGlance,
        Capability::SubagentOpen,
        Capability::SubagentStop,
        Capability::SignalTurnFinished,
        Capability::SignalSubagentFinished,
        Capability::SignalNeedsYou,
        Capability::TurnSend,
        Capability::TurnHold,
        Capability::TurnTakeBack,
        Capability::TurnInterrupt,
        Capability::TurnOptions,
        Capability::PromptQuestion,
        Capability::PromptPermission,
        Capability::CommandSlash,
        Capability::TurnGate,
        Capability::TurnSuggestedReply,
        Capability::AccountSwitch,
        Capability::AccountLanes,
        Capability::UsageLimits,
        Capability::UsageCost,
        Capability::CatalogModels,
        Capability::ClusterLogin,
        Capability::DelegateTarget,
        Capability::DelegateCaller,
        Capability::SetupRules,
        Capability::SetupSkills,
        Capability::SetupHooks,
        Capability::VersionDetect,
        Capability::VersionUpdate,
        Capability::SearchText,
        Capability::AccountManage,
        Capability::SessionRowAccount,
        Capability::SessionNewApp,
        Capability::SessionNewAgent,
        Capability::PhoneReply,
    ];

    pub fn id(self) -> &'static str {
        match self {
            Capability::SessionList => "session.list",
            Capability::SessionStatus => "session.status",
            Capability::SessionNew => "session.new",
            Capability::SessionStop => "session.stop",
            Capability::SessionRemove => "session.remove",
            Capability::SessionResume => "session.resume",
            Capability::SessionMove => "session.move",
            Capability::SessionCopyId => "session.copy_id",
            Capability::SessionClose => "session.close",
            Capability::SessionCloseAll => "session.close_all",
            Capability::SessionReload => "session.reload",
            Capability::SessionChrome => "session.chrome",
            Capability::SessionOpenFolder => "session.open_folder",
            Capability::SessionReveal => "session.reveal",
            Capability::SessionRename => "session.rename",
            Capability::SessionFork => "session.fork",
            Capability::SessionContinue => "session.continue",
            Capability::SessionMcpAdd => "session.mcp_add",
            Capability::FolderTrust => "folder.trust",
            Capability::ConversationRead => "conversation.read",
            Capability::ConversationFollow => "conversation.follow",
            Capability::ConversationContext => "conversation.context",
            Capability::SubagentList => "subagent.list",
            Capability::SubagentStatus => "subagent.status",
            Capability::SubagentGlance => "subagent.glance",
            Capability::SubagentOpen => "subagent.open",
            Capability::SubagentStop => "subagent.stop",
            Capability::SignalTurnFinished => "signal.turn_finished",
            Capability::SignalSubagentFinished => "signal.subagent_finished",
            Capability::SignalNeedsYou => "signal.needs_you",
            Capability::TurnSend => "turn.send",
            Capability::TurnHold => "turn.hold",
            Capability::TurnTakeBack => "turn.take_back",
            Capability::TurnInterrupt => "turn.interrupt",
            Capability::TurnOptions => "turn.options",
            Capability::PromptQuestion => "prompt.question",
            Capability::PromptPermission => "prompt.permission",
            Capability::CommandSlash => "command.slash",
            Capability::AccountSwitch => "account.switch",
            Capability::AccountLanes => "account.lanes",
            Capability::UsageLimits => "usage.limits",
            Capability::UsageCost => "usage.cost",
            Capability::CatalogModels => "catalog.models",
            Capability::DelegateTarget => "delegate.target",
            Capability::DelegateCaller => "delegate.caller",
            Capability::SetupRules => "setup.rules",
            Capability::SetupSkills => "setup.skills",
            Capability::SetupHooks => "setup.hooks",
            Capability::VersionDetect => "version.detect",
            Capability::VersionUpdate => "version.update",
            Capability::SearchText => "search.text",
            Capability::AccountManage => "account.manage",
            Capability::SessionRowAccount => "session.row_account",
            Capability::SessionNewApp => "session.new.app",
            Capability::SessionNewAgent => "session.new.agent",
            Capability::PhoneReply => "phone.reply",
            Capability::TurnGate => "turn.gate",
            Capability::SessionHistory => "session.history",
            Capability::ConversationVisualize => "conversation.visualize",
            Capability::TurnSuggestedReply => "turn.suggested_reply",
            Capability::ClusterLogin => "cluster.login",
        }
    }

    pub fn title(self) -> &'static str {
        match self {
            Capability::SessionList => "Session list",
            Capability::SessionStatus => "Session status",
            Capability::SessionNew => "New session",
            Capability::SessionStop => "Stop a session",
            Capability::SessionRemove => "Remove a session",
            Capability::SessionResume => "Resume a session",
            Capability::SessionMove => "Move a session",
            Capability::SessionCopyId => "Copy the session ID",
            Capability::SessionClose => "Close a session row",
            Capability::SessionCloseAll => "Close all rows for a tool",
            Capability::SessionReload => "Reload a session",
            Capability::SessionChrome => "Use Chrome",
            Capability::SessionOpenFolder => "Open the session folder",
            Capability::SessionReveal => "Reveal the session folder",
            Capability::SessionRename => "Rename a session",
            Capability::SessionFork => "Fork a session",
            Capability::SessionContinue => "Continue a session elsewhere",
            Capability::SessionMcpAdd => "Add an MCP server",
            Capability::FolderTrust => "Folder trust",
            Capability::ConversationRead => "Conversation",
            Capability::ConversationFollow => "Follow a running turn",
            Capability::ConversationContext => "Context size",
            Capability::SubagentList => "Subagent list",
            Capability::SubagentStatus => "Subagent status",
            Capability::SubagentGlance => "Subagent glance",
            Capability::SubagentOpen => "Open a subagent",
            Capability::SubagentStop => "Stop a subagent",
            Capability::SignalTurnFinished => "Turn finished",
            Capability::SignalSubagentFinished => "Subagent finished",
            Capability::SignalNeedsYou => "Needs you",
            Capability::TurnSend => "Send a message",
            Capability::TurnHold => "Hold a message",
            Capability::TurnTakeBack => "Take a message back",
            Capability::TurnInterrupt => "Interrupt a turn",
            Capability::TurnOptions => "Model and effort",
            Capability::PromptQuestion => "Answer a question",
            Capability::PromptPermission => "Answer a permission",
            Capability::CommandSlash => "Slash commands",
            Capability::AccountSwitch => "Switch accounts",
            Capability::AccountLanes => "Two accounts at once",
            Capability::UsageLimits => "Plan limits",
            Capability::UsageCost => "Cost",
            Capability::CatalogModels => "Model list",
            Capability::DelegateTarget => "Run delegated jobs",
            Capability::DelegateCaller => "Delegate from a session",
            Capability::SetupRules => "Rules",
            Capability::SetupSkills => "Skills",
            Capability::SetupHooks => "Hooks",
            Capability::VersionDetect => "Installed version",
            Capability::VersionUpdate => "Update",
            Capability::SearchText => "Search text",
            Capability::AccountManage => "Manage logins and endpoints",
            Capability::SessionRowAccount => "Account on the Mac Sidebar row",
            Capability::SessionNewApp => "New Session sheet",
            Capability::SessionNewAgent => "Start from an agent",
            Capability::PhoneReply => "Reply from the phone",
            Capability::TurnGate => "Gate on Stop",
            Capability::SessionHistory => "Completed sessions",
            Capability::ConversationVisualize => "Visualize",
            Capability::TurnSuggestedReply => "Suggested reply",
            Capability::ClusterLogin => "Login on a cluster worker",
        }
    }

    pub fn group(self) -> Group {
        match self {
            Capability::SessionList
            | Capability::SessionStatus
            | Capability::SessionNew
            | Capability::SessionStop
            | Capability::SessionRemove
            | Capability::SessionResume
            | Capability::SessionMove
            | Capability::SessionCopyId
            | Capability::SessionClose
            | Capability::SessionCloseAll
            | Capability::SessionReload
            | Capability::SessionChrome
            | Capability::SessionOpenFolder
            | Capability::SessionReveal
            | Capability::SessionRename
            | Capability::SessionFork
            | Capability::SessionContinue
            | Capability::SessionMcpAdd
            | Capability::FolderTrust
            | Capability::SessionHistory => Group::Sessions,
            Capability::ConversationRead
            | Capability::ConversationFollow
            | Capability::ConversationContext
            | Capability::ConversationVisualize => Group::Conversation,
            Capability::SubagentList
            | Capability::SubagentStatus
            | Capability::SubagentGlance
            | Capability::SubagentOpen
            | Capability::SubagentStop => Group::Subagents,
            Capability::SignalTurnFinished
            | Capability::SignalSubagentFinished
            | Capability::SignalNeedsYou => Group::Signals,
            Capability::TurnSend
            | Capability::TurnHold
            | Capability::TurnTakeBack
            | Capability::TurnInterrupt
            | Capability::TurnOptions
            | Capability::PromptQuestion
            | Capability::PromptPermission
            | Capability::CommandSlash
            | Capability::TurnGate
            | Capability::TurnSuggestedReply => Group::Turns,
            Capability::AccountSwitch
            | Capability::AccountLanes
            | Capability::UsageLimits
            | Capability::UsageCost
            | Capability::CatalogModels
            | Capability::ClusterLogin => Group::AccountsAndUsage,
            Capability::DelegateTarget | Capability::DelegateCaller => Group::Delegation,
            Capability::SetupRules | Capability::SetupSkills | Capability::SetupHooks => {
                Group::Setup
            }
            Capability::VersionDetect | Capability::VersionUpdate => Group::Versions,
            Capability::SearchText => Group::Search,
            Capability::AccountManage
            | Capability::SessionRowAccount
            | Capability::SessionNewApp
            | Capability::SessionNewAgent
            | Capability::PhoneReply => Group::Surfaces,
        }
    }

    pub fn parse(id: &str) -> Option<Capability> {
        Capability::ALL.into_iter().find(|c| c.id() == id)
    }
}
