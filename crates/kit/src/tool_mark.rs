#[cfg(target_os = "macos")]
use crate::Icon;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ToolMark {
    Claude,
    Codex,
    Antigravity,
    Notchling,
}

impl ToolMark {
    pub fn name(self) -> &'static str {
        match self {
            ToolMark::Claude => "Claude Code",
            ToolMark::Codex => "Codex",
            ToolMark::Antigravity => "Antigravity CLI",
            ToolMark::Notchling => "Notchling Agent",
        }
    }

    pub fn bundle_ids(self) -> &'static [&'static str] {
        match self {
            ToolMark::Claude => &["com.anthropic.claudefordesktop"],
            ToolMark::Codex => &["com.openai.codex"],
            ToolMark::Antigravity => &["com.google.antigravity", "com.google.antigravity-ide"],
            ToolMark::Notchling => &[],
        }
    }

    #[cfg(target_os = "macos")]
    pub(crate) fn icon(self) -> Icon {
        match self {
            ToolMark::Claude => Icon::Claude,
            ToolMark::Codex => Icon::Code,
            ToolMark::Antigravity => Icon::Paperplane,
            ToolMark::Notchling => Icon::Agent,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn notchling_agent_has_its_own_name_and_no_app_to_borrow_an_icon_from() {
        assert_eq!(ToolMark::Notchling.name(), "Notchling Agent");
        assert!(ToolMark::Notchling.bundle_ids().is_empty());
    }
}
