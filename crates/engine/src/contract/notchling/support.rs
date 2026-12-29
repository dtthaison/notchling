#![deny(clippy::wildcard_enum_match_arm)]

use crate::contract::{Capability, Support};

pub fn support(c: Capability) -> Support {
    match c {
        Capability::SessionList => Support::native("The session folders under its home"),
        Capability::SessionStatus => Support::native("The transcript tail, the lease and its host"),
        Capability::SessionNew => {
            Support::native("ACP session/new on a host the daemon starts, or a Terminal window")
        }
        Capability::SessionStop => Support::native("Closes the host; the session stays on disk"),
        Capability::SessionRemove => {
            Support::native("Closes an idle host, then moves the session to the Trash")
        }
        Capability::SessionResume => Support::native("ACP session/load on a host the daemon opens"),
        Capability::SessionMove => Support::not_applicable("No accounts or lanes"),
        Capability::SessionCopyId => Support::native("Copy the provider ID in Chat"),
        Capability::SessionClose => Support::native("Hide the row in Chat until it is used again"),
        Capability::SessionCloseAll => Support::native("Hide this tool’s rows in Chat"),
        Capability::SessionOpenFolder => Support::native("Open the local workspace in Finder"),
        Capability::SessionReveal => Support::native("Select the local workspace in Finder"),
        Capability::SessionReload => {
            Support::not_applicable("The hosted session opens a fresh host on resume")
        }
        Capability::SessionChrome => {
            Support::not_applicable("The hosted agent has no Claude Code Chrome flag")
        }
        Capability::SessionRename => {
            Support::not_applicable("The hosted agent exposes no rename operation")
        }
        Capability::SessionFork => {
            Support::not_applicable("The hosted agent exposes no fork operation")
        }
        Capability::SessionContinue => {
            Support::not_applicable("The hosted agent has no handoff to continue from")
        }
        Capability::SessionMcpAdd => {
            Support::not_applicable("The sheet adds servers to Claude Code only")
        }
        Capability::FolderTrust => Support::native("Its own trusted folder list"),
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
        Capability::TurnSend => Support::native("ACP session/prompt, through the Outbox"),
        Capability::TurnHold => Support::native("Queued lines in the agent, steer or queue"),
        Capability::TurnTakeBack => Support::native("A dropped line, taken back through the host"),
        Capability::TurnInterrupt => Support::native("ACP session/cancel on the host"),
        Capability::TurnOptions => Support::native("ACP set_config_option: model, mode, effort"),
        Capability::PromptQuestion => Support::native("The _notchling/ask request, as an Ask card"),
        Capability::PromptPermission => {
            Support::native("ACP request_permission, as a permission card")
        }
        Capability::CommandSlash => {
            Support::native("session.commands lists built-ins in Chat; session.command runs them")
        }
        Capability::AccountSwitch => Support::not_applicable("Endpoints, not accounts"),
        Capability::AccountLanes => Support::not_applicable("Endpoints, not accounts"),
        Capability::UsageLimits => Support::not_applicable("No plan to limit; a 429 is an error"),
        Capability::UsageCost => Support::native("Usage lines priced from the catalog"),
        Capability::CatalogModels => Support::native("Each endpoint's model list over the catalog"),
        Capability::DelegateTarget => Support::native(
            "notchling delegate agent runs notchling agent -p (delegate/agent_target.rs)",
        ),
        Capability::DelegateCaller => {
            Support::native("notchling delegate: NOTCHLING_AGENT_SESSION")
        }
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
        Capability::SessionNewApp => Support::native("New Session sheet, Notchling Agent section"),
        Capability::SessionNewAgent => Support::native("session.start with tool agent"),
        Capability::PhoneReply => Support::native("The hosted channel takes phone replies"),
        Capability::TurnGate => Support::native(
            "Holds the turn: the agent loop asks _notchling/gate before it ends a turn",
        ),
        Capability::SessionHistory => {
            Support::native("Show Completed pages finished Notchling Agent transcripts")
        }
        Capability::ConversationVisualize => Support::native(
            "viz reads the session file's conversation for the phone's Visualize tab",
        ),
        Capability::TurnSuggestedReply => {
            Support::gap("phase 6: #476, suggested replies come from Claude Code job files only")
        }
        Capability::ClusterLogin => {
            Support::not_applicable("Not sent; the endpoint and its key stay in the worker's vault")
        }
    }
}
