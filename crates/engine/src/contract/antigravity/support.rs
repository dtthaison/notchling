#![deny(clippy::wildcard_enum_match_arm)]

use crate::contract::{Capability, Flow, Support};

pub fn support(c: Capability) -> Support {
    match c {
        Capability::SessionList => Support::native("The summaries copy, nesting_depth 0"),
        Capability::SessionStatus => Support::native("Its agy acp, else the holder's log"),
        Capability::SessionNew => Support::native("ACP session/new, shown as a draft row"),
        Capability::SessionStop => Support::native("Closes its agy acp"),
        Capability::SessionRemove => {
            Support::native("Hidden until it is used again; Antigravity keeps the conversation")
        }
        Capability::SessionResume => {
            Support::native("ACP session/load for saved CLI conversations")
        }
        Capability::SessionMove => {
            Support::not_applicable("One Antigravity login per Mac; a switch moves every session")
        }
        Capability::SessionCopyId => Support::native("Copy the provider ID in Chat"),
        Capability::SessionClose => Support::native("Hide the row in Chat until it is used again"),
        Capability::SessionCloseAll => Support::native("Hide this tool’s rows in Chat"),
        Capability::SessionOpenFolder => Support::native("Open the local workspace in Finder"),
        Capability::SessionReveal => Support::native("Select the local workspace in Finder"),
        Capability::SessionReload => {
            Support::not_applicable("Antigravity loads sessions through ACP")
        }
        Capability::SessionChrome => {
            Support::not_applicable("Antigravity has no Claude Code Chrome flag")
        }
        Capability::SessionRename => {
            Support::not_applicable("The CLI and ACP integration expose no rename operation")
        }
        Capability::SessionFork => {
            Support::not_applicable("The provider does not advertise ACP session/fork")
        }
        Capability::SessionContinue => {
            Support::not_applicable("A handoff reads Claude Code and Codex transcripts only")
        }
        Capability::SessionMcpAdd => {
            Support::not_applicable("The sheet adds servers to Claude Code only")
        }
        Capability::FolderTrust => Support::native("trustedWorkspaces through agy_trust"),
        Capability::ConversationRead => Support::native("ACP session/load, else the log"),
        Capability::ConversationFollow => Support::native("ACP updates, else the log"),
        Capability::ConversationContext => {
            Support::native("Tokens in the log; the window is the catalog's")
        }
        Capability::SubagentList => {
            Support::native("Summaries rows whose parent_conversation_id is the session")
        }
        Capability::SubagentStatus => {
            Support::native("Summaries status and killed, send_message, the parent's [Message]")
        }
        Capability::SubagentGlance => Support::native("The child log's tokens and newest step"),
        Capability::SubagentOpen => Support::native("The child's log"),
        Capability::SubagentStop => Support::not_applicable(
            "The Agent Manager's kill is inside agy; Notchling can't reach it",
        ),
        Capability::SignalTurnFinished => {
            Support::native("ACP stopReason; log PLANNER_RESPONSE DONE")
        }
        Capability::SignalSubagentFinished => {
            Support::gap("phase 2: the child goes idle after send_message")
        }
        Capability::SignalNeedsYou => Support::native("ACP request_permission"),
        Capability::TurnSend => Support::native("ACP session/prompt"),
        Capability::TurnHold => Support::fallback(
            Flow::HeldQueue,
            "agy acp takes one prompt per turn; Notchling holds the rest. The sidecar doesn't hold",
        ),
        Capability::TurnTakeBack => Support::native(
            "Held until agy starts on it; the sidecar gives it back only before it picks it up",
        ),
        Capability::TurnInterrupt => Support::native("ACP session/cancel"),
        Capability::TurnOptions => Support::native("ACP session/set_config_option"),
        Capability::PromptQuestion => {
            Support::not_applicable("ACP carries permission requests only")
        }
        Capability::PromptPermission => Support::native("ACP request_permission"),
        Capability::CommandSlash => Support::native("session.commands lists available_commands_update in Chat"),
        Capability::AccountSwitch => Support::native("The Keychain item and its mirror file"),
        Capability::AccountLanes => Support::not_applicable("One Antigravity login per Mac"),
        Capability::UsageLimits => Support::native("The local language server"),
        Capability::UsageCost => Support::native("Log token counts priced from the catalog"),
        Capability::CatalogModels => Support::gap("phase 5: context windows in catalog.json"),
        Capability::DelegateTarget => Support::native("agy acp"),
        Capability::DelegateCaller => Support::fallback(
            Flow::ProcessTree,
            "notchling delegate: NOTCHLING_SESSION, else the process tree",
        ),
        Capability::SetupRules => Support::gap("design: 0019"),
        Capability::SetupSkills => Support::native("install::skills writes the notchling-* skills"),
        Capability::SetupHooks => Support::native(
            "The sidecar writes PreToolUse and PreInvocation to hooks.json; agy has no Stop hook",
        ),
        Capability::VersionDetect => Support::gap("design: version-sync"),
        Capability::VersionUpdate => Support::gap("design: version-sync"),
        Capability::SearchText => {
            Support::gap_meanwhile("phase 5: text from its logs", Flow::TitleIndex)
        }
        Capability::AccountManage => Support::native("Accounts tab; notchling accounts"),
        Capability::SessionRowAccount => Support::native(
            "Mac Sidebar row: the active login's email; the phone row has no account field",
        ),
        Capability::SessionNewApp => Support::native("New Session sheet, Antigravity section"),
        Capability::SessionNewAgent => Support::native("session.start with tool agy"),
        Capability::PhoneReply => Support::native("The ACP channel takes phone replies"),
        Capability::TurnGate => Support::native(
            "After the turn: agy has no Stop hook, so a failure goes back as the next message",
        ),
        Capability::SessionHistory => Support::gap(
            "v2: #476, its sessions are in its own database, not in files that paged history can read",
        ),
        Capability::ConversationVisualize => {
            Support::native("viz reads the ACP, app or log conversation for the phone's Visualize tab")
        }
        Capability::TurnSuggestedReply => {
            Support::gap("phase 6: #476, suggested replies come from Claude Code job files only")
        }
        Capability::ClusterLogin => {
            Support::not_applicable("Not sent; log in on the worker with agy")
        }
    }
}
