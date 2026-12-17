use super::Tool;
use crate::transcript::model::Conversation;

pub fn conversation(row_id: &str, path: &str) -> Option<Conversation> {
    match Tool::of_row(row_id) {
        Some(Tool::Codex) => Some(crate::transcript::codex::read(path)),
        Some(Tool::Antigravity) | Some(Tool::Notchling) => None,
        Some(Tool::Claude) | None => Some(crate::transcript::conversation::read(path)),
    }
}
