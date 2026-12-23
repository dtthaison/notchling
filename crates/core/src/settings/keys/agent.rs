use super::{choice, key, KeySpec, D, K};

pub const KEYS: &[KeySpec] = &[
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
];
