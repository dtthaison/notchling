use super::{choice, key, KeySpec, D, K};

pub const KEYS: &[KeySpec] = &[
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
];
