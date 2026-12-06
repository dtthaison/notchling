#![deny(clippy::wildcard_enum_match_arm)]

use crate::contract::{Capability, Support};

pub fn support(c: Capability) -> Support {
    match c {
        Capability::SessionList => Support::native("The session folders under its home"),
        Capability::SessionStatus => Support::native("The transcript tail, the lease and its host"),
        Capability::SessionNew => {
            Support::gap("phase 5: ACP session/new on a host the daemon starts")
        }
        Capability::SessionStop => Support::gap("phase 5: closes the host"),
        Capability::SessionRemove => Support::gap("phase 5: moves the session to archived"),
        Capability::SessionResume => {
            Support::not_applicable("No process to bring back; the next message loads it")
        }
        Capability::SessionMove => Support::not_applicable("No accounts or lanes"),
        Capability::FolderTrust => Support::gap("phase 5: its own trust list"),
        Capability::ConversationRead => Support::native("Its own transcript"),
        Capability::ConversationFollow => Support::native("A file watch on its transcript"),
        Capability::ConversationContext => Support::native("Usage lines and the endpoint's window"),
        Capability::SubagentList
        | Capability::SubagentStatus
        | Capability::SubagentGlance
        | Capability::SubagentOpen
        | Capability::SubagentStop => Support::not_applicable("No subagents in v1"),
        Capability::SignalTurnFinished => Support::native("Its turn_end transcript line"),
        Capability::SignalSubagentFinished => Support::not_applicable("No subagents in v1"),
        Capability::SignalNeedsYou => {
            Support::native("A permission waiting, or a turn that ended to ask")
        }
        Capability::TurnSend => Support::gap("phase 5: ACP session/prompt"),
        Capability::TurnHold => Support::gap("phase 5: queued lines, steer or queue"),
        Capability::TurnTakeBack => Support::gap("phase 5: a dropped line"),
        Capability::TurnInterrupt => Support::gap("phase 5: ACP session/cancel"),
        Capability::TurnOptions => Support::gap("phase 5: model, mode and effort"),
        Capability::PromptQuestion => Support::gap("phase 5: the Ask tool"),
        Capability::PromptPermission => Support::gap("phase 5: permission cards"),
        Capability::CommandSlash => Support::gap("v2: slash commands"),
        Capability::AccountSwitch => Support::not_applicable("Endpoints, not accounts"),
        Capability::AccountLanes => Support::not_applicable("Endpoints, not accounts"),
        Capability::UsageLimits => Support::not_applicable("No plan to limit; a 429 is an error"),
        Capability::UsageCost => Support::native("Usage lines priced from the catalog"),
        Capability::CatalogModels => Support::native("Each endpoint's model list over the catalog"),
        Capability::DelegateTarget => Support::gap("v2: notchling delegate to its agent"),
        Capability::DelegateCaller => Support::native("NOTCHLING_AGENT_SESSION"),
        Capability::SetupRules => Support::not_applicable("Its rules are built in"),
        Capability::SetupSkills => Support::native("It reads the skill folders itself"),
        Capability::SetupHooks => Support::not_applicable("Notchling is its host"),
        Capability::VersionDetect => Support::not_applicable("It is the notchling binary"),
        Capability::VersionUpdate => Support::not_applicable("It updates with the app"),
        Capability::SearchText => Support::native("Text from its transcripts"),
        Capability::AccountManage => {
            Support::native("Accounts > Agent tab; notchling agent endpoint add|test|remove")
        }
        Capability::SessionRowAccount => Support::native(
            "Mac Sidebar row: its endpoint and model; the phone row has no endpoint field",
        ),
        Capability::SessionNewApp => {
            Support::gap("phase 5: a section in the New Session sheet (#213)")
        }
        Capability::SessionNewAgent => Support::native("session.start with tool agent"),
        Capability::PhoneReply => Support::gap("phase 5: needs turn.send; no phone channel yet"),
    }
}
