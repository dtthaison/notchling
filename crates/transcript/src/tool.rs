use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Tool {
    Claude,
    Codex,
    #[serde(alias = "agy")]
    Antigravity,
    #[serde(alias = "notchling-agent")]
    Notchling,
}

impl Tool {
    pub const ALL: [Tool; 3] = [Tool::Claude, Tool::Codex, Tool::Antigravity];

    pub const PROVIDERS: [Tool; 4] = [
        Tool::Claude,
        Tool::Codex,
        Tool::Antigravity,
        Tool::Notchling,
    ];

    pub fn parse(name: &str) -> Option<Tool> {
        match name {
            "claude" => Some(Tool::Claude),
            "codex" => Some(Tool::Codex),
            "antigravity" | "agy" => Some(Tool::Antigravity),
            "notchling" | "notchling-agent" => Some(Tool::Notchling),
            _ => None,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Tool::Claude => "claude",
            Tool::Codex => "codex",
            Tool::Antigravity => "antigravity",
            Tool::Notchling => "notchling",
        }
    }

    pub fn title(self) -> &'static str {
        match self {
            Tool::Claude => "Claude Code",
            Tool::Codex => "Codex",
            Tool::Antigravity => "Antigravity",
            Tool::Notchling => "Notchling Agent",
        }
    }

    pub fn index(self) -> usize {
        self as usize
    }

    pub fn of_row(row_id: &str) -> Option<Tool> {
        if row_id.starts_with("codex:") || row_id.starts_with("codex-new:") {
            Some(Tool::Codex)
        } else if row_id.starts_with("antigravity:")
            || row_id.starts_with("antigravity-new:")
            || row_id.starts_with("agy:")
            || row_id.starts_with("agy-new:")
        {
            Some(Tool::Antigravity)
        } else if row_id.starts_with("notchling:") || row_id.starts_with("notchling-new:") {
            Some(Tool::Notchling)
        } else if row_id.starts_with("claude-new:") || is_claude_id(row_id) {
            Some(Tool::Claude)
        } else {
            None
        }
    }

    pub fn of_session(row_id: &str) -> Option<Tool> {
        Tool::of_row(row_id).or_else(|| {
            let bare = !row_id.is_empty() && !row_id.contains(':');
            bare.then_some(Tool::Claude)
        })
    }

    pub fn row_prefix(self) -> &'static str {
        match self {
            Tool::Claude => "",
            Tool::Codex => "codex:",
            Tool::Antigravity => "antigravity:",
            Tool::Notchling => "notchling:",
        }
    }

    pub fn session_row_ids(tool: &str, session_id: &str) -> Vec<String> {
        let prefix = match Tool::parse(tool) {
            Some(Tool::Codex) => "codex:",
            Some(Tool::Antigravity) => "agy:",
            Some(Tool::Notchling) => "notchling:",
            Some(Tool::Claude) | None => "",
        };
        let mut ids = vec![session_id.to_string()];
        if !prefix.is_empty() && !session_id.contains(':') {
            ids.insert(0, format!("{prefix}{session_id}"));
        }
        ids
    }
}

fn is_claude_id(row_id: &str) -> bool {
    crate::text::is_uuid(row_id)
        || (row_id.len() == 8 && row_id.bytes().all(|b| b.is_ascii_hexdigit()))
}
