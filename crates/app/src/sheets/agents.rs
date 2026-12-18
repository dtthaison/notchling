use notchling_engine::install::hooks::{
    FENCE_EVENT, FENCE_MATCHER, GATE_EVENT, GUARD_START_EVENT, GUARD_STOP_EVENT, GUARD_TOOLS,
};
use notchling_locale::{self as t, Text};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Page {
    Changed,
    General,
    Notch,
    Chat,
    Search,
    KeepAwake,
    Agent(Tool),
    Delegation,
    Limits,
    Costs,
    Permissions,
    Organizations,
    Delivery,
    Autonomy,
    Checks,
    Activity,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Group {
    Top,
    General,
    Agents,
    Notchling,
}

impl Page {
    pub const ALL: [Page; 19] = [
        Page::Changed,
        Page::General,
        Page::Notch,
        Page::Chat,
        Page::Search,
        Page::KeepAwake,
        Page::Agent(Tool::ClaudeCode),
        Page::Agent(Tool::Codex),
        Page::Agent(Tool::Antigravity),
        Page::Agent(Tool::NotchlingAgent),
        Page::Delegation,
        Page::Limits,
        Page::Costs,
        Page::Permissions,
        Page::Organizations,
        Page::Delivery,
        Page::Autonomy,
        Page::Checks,
        Page::Activity,
    ];

    pub fn title(self) -> &'static str {
        match self {
            Page::Changed => t::settings::page_changed(),
            Page::General => t::settings::page_general(),
            Page::Notch => t::settings::page_notch_attention(),
            Page::Chat => t::settings::section_chat(),
            Page::Search => t::settings::section_search(),
            Page::KeepAwake => t::settings::page_keep_awake(),
            Page::Agent(tool) => tool.title(),
            Page::Delegation => t::settings::section_delegation(),
            Page::Limits => t::settings::page_limits(),
            Page::Costs => t::settings::page_costs(),
            Page::Permissions => t::settings::section_daemon(),
            Page::Organizations => t::organizations::page(),
            Page::Delivery => t::settings::page_delivery(),
            Page::Autonomy => t::settings::page_autonomy(),
            Page::Checks => t::settings::page_checks(),
            Page::Activity => t::settings::page_activity(),
        }
    }

    pub fn id(self) -> &'static str {
        match self {
            Page::Changed => "changed",
            Page::General => "general",
            Page::Notch => "notch",
            Page::Chat => "chat",
            Page::Search => "search",
            Page::KeepAwake => "keep-awake",
            Page::Agent(tool) => tool.id(),
            Page::Delegation => "delegation",
            Page::Limits => "limits",
            Page::Costs => "costs",
            Page::Permissions => "permissions",
            Page::Organizations => "organizations",
            Page::Delivery => "delivery",
            Page::Autonomy => "autonomy",
            Page::Checks => "checks",
            Page::Activity => "activity",
        }
    }

    pub fn from_id(id: &str) -> Option<Page> {
        Page::ALL.into_iter().find(|p| p.id() == id)
    }

    pub fn group(self) -> Group {
        match self {
            Page::Changed => Group::Top,
            Page::General | Page::Notch | Page::Chat | Page::Search | Page::KeepAwake => {
                Group::General
            }
            Page::Agent(_) | Page::Delegation | Page::Limits | Page::Costs => Group::Agents,
            Page::Permissions
            | Page::Organizations
            | Page::Delivery
            | Page::Autonomy
            | Page::Checks
            | Page::Activity => Group::Notchling,
        }
    }
}

impl Group {
    pub fn title(self) -> Option<&'static str> {
        match self {
            Group::Top => None,
            Group::General => Some(t::settings::page_general()),
            Group::Agents => Some(t::settings::page_agents()),
            Group::Notchling => Some(t::settings::group_notchling()),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Tool {
    ClaudeCode,
    Codex,
    Antigravity,
    NotchlingAgent,
}

impl Tool {
    pub const ALL: [Tool; 4] = [
        Tool::ClaudeCode,
        Tool::Codex,
        Tool::Antigravity,
        Tool::NotchlingAgent,
    ];

    pub fn title(self) -> &'static str {
        match self {
            Tool::ClaudeCode => t::settings::tool_claude_code(),
            Tool::Codex => t::settings::tool_codex(),
            Tool::Antigravity => t::settings::tool_antigravity(),
            Tool::NotchlingAgent => t::settings::tool_notchling_agent(),
        }
    }

    pub fn id(self) -> &'static str {
        match self {
            Tool::ClaudeCode => "claude-code",
            Tool::Codex => "codex",
            Tool::Antigravity => "antigravity",
            Tool::NotchlingAgent => "notchling-agent",
        }
    }

    pub fn from_id(id: &str) -> Option<Tool> {
        Tool::ALL.into_iter().find(|t| t.id() == id)
    }

    pub fn contract(self) -> notchling_engine::contract::Tool {
        match self {
            Tool::ClaudeCode => notchling_engine::contract::Tool::Claude,
            Tool::Codex => notchling_engine::contract::Tool::Codex,
            Tool::Antigravity => notchling_engine::contract::Tool::Antigravity,
            Tool::NotchlingAgent => notchling_engine::contract::Tool::Notchling,
        }
    }

    pub fn preview(self) -> bool {
        !notchling_engine::contract::Registry::standard()
            .preview(self.contract())
            .is_empty()
    }

    pub fn sections(self) -> &'static [Section] {
        match self {
            Tool::ClaudeCode => &[
                Section::Settings,
                Section::Client,
                Section::Chrome,
                Section::Hooks,
                Section::Capabilities,
            ],
            Tool::Codex | Tool::Antigravity => &[Section::Settings, Section::Capabilities],
            Tool::NotchlingAgent => &[Section::Settings],
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Section {
    Settings,
    Client,
    Chrome,
    Hooks,
    Capabilities,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HookInfo {
    pub event: &'static str,
    pub matcher: &'static str,
    pub what: Text,
}

pub const HOOKS: [HookInfo; 10] = [
    HookInfo {
        event: "PermissionRequest",
        matcher: "*",
        what: t::settings::HOOK_PERMISSION_REQUEST,
    },
    HookInfo {
        event: "PreToolUse",
        matcher: "AskUserQuestion",
        what: t::settings::HOOK_ASK_USER_QUESTION,
    },
    HookInfo {
        event: "PreToolUse",
        matcher: "Artifact",
        what: t::settings::HOOK_ARTIFACT_READ,
    },
    HookInfo {
        event: "PostToolUse",
        matcher: "Artifact",
        what: t::settings::HOOK_ARTIFACT_SAVED,
    },
    HookInfo {
        event: "PostToolUseFailure",
        matcher: "Artifact",
        what: t::settings::HOOK_ARTIFACT_READ_FAILED,
    },
    HookInfo {
        event: FENCE_EVENT,
        matcher: FENCE_MATCHER,
        what: t::settings::HOOK_FENCE,
    },
    HookInfo {
        event: FENCE_EVENT,
        matcher: GUARD_TOOLS,
        what: t::settings::HOOK_GUARD_TOOLS,
    },
    HookInfo {
        event: GUARD_START_EVENT,
        matcher: FENCE_MATCHER,
        what: t::settings::HOOK_GUARD_START,
    },
    HookInfo {
        event: GUARD_STOP_EVENT,
        matcher: FENCE_MATCHER,
        what: t::settings::HOOK_GUARD_STOP,
    },
    HookInfo {
        event: GATE_EVENT,
        matcher: FENCE_MATCHER,
        what: t::settings::HOOK_GATE_STOP,
    },
];

pub fn info(event: &str, matcher: &str) -> Option<&'static HookInfo> {
    HOOKS
        .iter()
        .find(|h| h.event == event && h.matcher == matcher)
}
