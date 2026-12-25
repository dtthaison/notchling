use crate::transcript::model::{ChatItem, Conversation, DiffLine, ItemKind, ToolCall};
use std::mem::size_of;

fn call(call: &ToolCall) -> usize {
    let diff: usize = call
        .diff
        .iter()
        .map(|line| size_of::<DiffLine>() + line.text.len())
        .sum();
    let images: usize = call.images().iter().map(|image| image.data.len()).sum();
    size_of::<ToolCall>()
        + call.id.len()
        + call.name.len()
        + call.title.len()
        + call.input.len()
        + call.output.as_ref().map_or(0, String::len)
        + call.description.len()
        + diff
        + images
}

fn item(item: &ChatItem) -> usize {
    let held = match &item.kind {
        ItemKind::User { text, pastes, .. } => {
            text.len() + pastes.iter().map(String::len).sum::<usize>()
        }
        ItemKind::Assistant { text }
        | ItemKind::Thinking { text, .. }
        | ItemKind::Notice { text, .. }
        | ItemKind::CommandOutput { text } => text.len(),
        ItemKind::Tools(calls) => calls.iter().map(call).sum(),
        ItemKind::TurnEnd { .. } => 0,
    };
    size_of::<ChatItem>() + item.id.len() + held
}

pub(super) fn bytes(conversation: &Conversation) -> usize {
    size_of::<Conversation>() + conversation.items.iter().map(item).sum::<usize>()
}
