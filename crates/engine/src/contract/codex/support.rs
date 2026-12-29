#![deny(clippy::wildcard_enum_match_arm)]

use crate::contract::{Capability, Flow, Support};

pub fn support(c: Capability) -> Support {
    match c {
        Capability::SessionList => Support::native("Rollouts under CODEX_HOME/sessions"),
        Capability::SessionStatus => {
            Support::native("Rollout tail (turn_open) and Notchling's own runs")
        }
        Capability::SessionNew => Support::native("First codex exec turn, shown as a draft row"),
        Capability::SessionStop => Support::native("Interrupt the daemon’s running Codex process"),
        Capability::SessionRemove => Support::native("codex delete"),
        Capability::SessionResume => Support::native("Open codex resume in Chat’s terminal"),
        Capability::SessionMove => Support::gap("phase 5: a lane needs its own CODEX_HOME"),
        Capability::SessionCopyId => Support::native("Copy the provider ID in Chat"),
        Capability::SessionClose => Support::native("Hide the row in Chat until it is used again"),
        Capability::SessionCloseAll => Support::native("Hide this tool’s rows in Chat"),
        Capability::SessionOpenFolder => Support::native("Open the local workspace in Finder"),
        Capability::SessionReveal => Support::native("Select the local workspace in Finder"),
        Capability::SessionReload => {
            Support::not_applicable("Each Codex turn already reloads the saved conversation")
        }
        Capability::SessionChrome => {
            Support::native("Chrome DevTools MCP server on the session's next turn")
        }
        Capability::SessionRename => Support::native("Codex app-server thread/name/set"),
        Capability::SessionFork => Support::native("Codex app-server thread/fork"),
        Capability::SessionContinue => {
            Support::native("A Claude Code session that starts from a handoff")
        }
        Capability::SessionMcpAdd => {
            Support::not_applicable("The sheet adds servers to Claude Code only")
        }
        Capability::FolderTrust => Support::not_applicable(
            "codex exec asks no trust question; the sandbox is set per turn",
        ),
        Capability::ConversationRead => Support::native("The rollout reader"),
        Capability::ConversationFollow => {
            Support::native("File watch on the rollout, --json for its own runs")
        }
        Capability::ConversationContext => Support::native("model_context_window in the rollout"),
        Capability::SubagentList => {
            Support::native("child rollouts whose first session_meta names the parent")
        }
        Capability::SubagentStatus => {
            Support::native("the child's task_complete, error or turn_aborted")
        }
        Capability::SubagentGlance => Support::native("the child's token_count and newest call"),
        Capability::SubagentOpen => Support::native("the rollout from the child's own turn"),
        Capability::SubagentStop => {
            Support::not_applicable("Only the model's interrupt_agent stops a Codex subagent")
        }
        Capability::SignalTurnFinished => {
            Support::native("task_complete and turn_aborted in the rollout")
        }
        Capability::SignalSubagentFinished => Support::gap("phase 2: the child's task_complete"),
        Capability::SignalNeedsYou => Support::not_applicable("codex exec never asks"),
        Capability::TurnSend => Support::native("codex exec resume"),
        Capability::TurnHold => Support::fallback(
            Flow::HeldQueue,
            "codex exec takes one message per turn; Notchling holds the rest",
        ),
        Capability::TurnTakeBack => {
            Support::native("Notchling holds it in its outbox until the turn starts on it")
        }
        Capability::TurnInterrupt => Support::native("SIGINT"),
        Capability::TurnOptions => Support::native("Model and effort per turn"),
        Capability::PromptQuestion => Support::not_applicable("codex exec can't ask a question"),
        Capability::PromptPermission => {
            Support::not_applicable("Codex turns run in a sandbox and never ask")
        }
        Capability::CommandSlash => {
            Support::native("session.commands lists Codex's built-ins and prompts in Chat")
        }
        Capability::AccountSwitch => Support::native("Saved logins in auth.json"),
        Capability::AccountLanes => Support::gap("phase 5: CODEX_HOME per account"),
        Capability::UsageLimits => Support::native("Plan limits from the provider's usage source"),
        Capability::UsageCost => Support::native("Rollout token counts priced from the catalog"),
        Capability::CatalogModels => Support::native("models_cache.json"),
        Capability::DelegateTarget => Support::native("codex exec"),
        Capability::DelegateCaller => Support::native("notchling delegate: CODEX_THREAD_ID"),
        Capability::SetupRules => Support::gap("design: 0019"),
        Capability::SetupSkills => Support::native("install::skills writes the notchling-* skills"),
        Capability::SetupHooks => Support::gap("design: 0019 (planned not applicable)"),
        Capability::VersionDetect => Support::gap("design: version-sync"),
        Capability::VersionUpdate => Support::gap("design: version-sync"),
        Capability::SearchText => Support::native("Rollout text in Search's sessions corpus"),
        Capability::AccountManage => Support::native("Accounts tab; notchling accounts"),
        Capability::SessionRowAccount => Support::native(
            "Mac Sidebar row: the active login's email; the phone row has no account field",
        ),
        Capability::SessionNewApp => Support::native("New Session sheet, Codex section"),
        Capability::SessionNewAgent => Support::native("session.start with tool codex"),
        Capability::PhoneReply => Support::native("The exec channel takes phone replies"),
        Capability::TurnGate => Support::native(
            "After the turn: Codex has no Stop hook, so a failure goes back as the next message",
        ),
        Capability::SessionHistory => {
            Support::native("Show Completed pages finished Codex rollouts")
        }
        Capability::ConversationVisualize => {
            Support::native("viz reads the rollout's conversation for the phone's Visualize tab")
        }
        Capability::TurnSuggestedReply => {
            Support::gap("phase 6: #476, suggested replies come from Claude Code job files only")
        }
        Capability::ClusterLogin => {
            Support::not_applicable("Not sent; log in on the worker with codex login")
        }
    }
}
