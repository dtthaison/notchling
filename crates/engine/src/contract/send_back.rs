use crate::outbox::Tool;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WhenSending {
    Committed,
    UntilTyped,
    LoadsFirst,
}

impl Tool {
    pub fn holds_until_start(self) -> bool {
        match self {
            Tool::Claude => false,
            Tool::Codex | Tool::Antigravity | Tool::Notchling => true,
        }
    }

    pub fn when_sending(self) -> WhenSending {
        match self {
            Tool::Antigravity => WhenSending::LoadsFirst,
            Tool::Claude => WhenSending::UntilTyped,
            Tool::Codex | Tool::Notchling => WhenSending::Committed,
        }
    }
}
