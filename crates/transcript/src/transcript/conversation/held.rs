use crate::transcript::model::{ChatItem, Conversation, DiffLine, ItemKind, ToolCall};
use std::mem::{size_of, take};
use std::sync::Arc;

pub(crate) fn items(shown: Arc<Conversation>) -> Vec<ChatItem> {
    Arc::unwrap_or_clone(shown).items
}

pub(crate) fn tighten(items: &mut Vec<ChatItem>) {
    items.shrink_to_fit();
    for item in items {
        match &mut item.kind {
            ItemKind::User { text, .. }
            | ItemKind::Assistant { text }
            | ItemKind::Thinking { text, .. }
            | ItemKind::Notice { text, .. }
            | ItemKind::CommandOutput { text } => text.shrink_to_fit(),
            ItemKind::Tools(calls) => {
                calls.shrink_to_fit();
                for call in calls {
                    call.title.shrink_to_fit();
                    call.input.shrink_to_fit();
                    call.diff.shrink_to_fit();
                    if let Some(output) = &mut call.output {
                        output.shrink_to_fit();
                    }
                }
            }
            ItemKind::TurnEnd { .. } => {}
        }
    }
}

pub(super) fn empty(item: &mut ChatItem) {
    match &mut item.kind {
        ItemKind::User { text, pastes, .. } => {
            take(text);
            take(pastes);
        }
        ItemKind::Assistant { text }
        | ItemKind::Thinking { text, .. }
        | ItemKind::Notice { text, .. }
        | ItemKind::CommandOutput { text } => {
            take(text);
        }
        ItemKind::Tools(calls) => {
            for call in calls {
                call.output = None;
                take(&mut call.diff);
                if let Some(browser) = &mut call.browser {
                    take(&mut browser.images);
                }
            }
        }
        ItemKind::TurnEnd { .. } => {}
    }
}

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

pub(crate) fn bytes(shown: &Arc<Conversation>) -> usize {
    size_of::<Conversation>() + shown.items.iter().map(item).sum::<usize>()
}
