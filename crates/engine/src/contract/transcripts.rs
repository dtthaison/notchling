use super::Tool;
use crate::transcript::model::{Conversation, ItemKind};

pub fn readable(tool: Tool) -> bool {
    match tool {
        Tool::Claude | Tool::Codex => true,
        Tool::Antigravity | Tool::Notchling => false,
    }
}

pub fn unread() -> Vec<&'static str> {
    Tool::PROVIDERS
        .into_iter()
        .filter(|t| !readable(*t))
        .map(Tool::title)
        .collect()
}

fn rollout_ids(path: &str, conversation: &mut Conversation) {
    let session = std::path::Path::new(path)
        .file_stem()
        .map_or_else(String::new, |s| s.to_string_lossy().into_owned());
    for item in &mut conversation.items {
        if matches!(item.kind, ItemKind::User { .. }) {
            item.id = format!("{session}/{}", item.id);
        }
    }
}

pub fn sourced(row_id: &str, path: &str) -> Option<Conversation> {
    let mut conversation = conversation(row_id, path)?;
    match Tool::of_row(row_id) {
        Some(Tool::Codex) => rollout_ids(path, &mut conversation),
        Some(Tool::Antigravity) | Some(Tool::Notchling) => return None,
        Some(Tool::Claude) | None => {
            crate::transcript::conversation::stable_user_ids(path, &mut conversation)
        }
    }
    Some(conversation)
}

pub fn conversation(row_id: &str, path: &str) -> Option<Conversation> {
    match Tool::of_row(row_id) {
        Some(Tool::Codex) => Some(crate::transcript::codex::read(path)),
        Some(Tool::Antigravity) | Some(Tool::Notchling) => None,
        Some(Tool::Claude) | None => Some(crate::transcript::conversation::read(path)),
    }
}
