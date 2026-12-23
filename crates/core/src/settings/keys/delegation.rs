use super::{key, KeySpec, D, K};

pub const KEYS: &[KeySpec] = &[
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
];
