use super::conversation::held;
use super::model::{ChatItem, ItemKind};
use std::collections::HashMap;

pub const LATEST_ITEMS: usize = 60;

pub const REPLY_CHARS: usize = 3000;

const ITEMS_BETWEEN_TRIMS: usize = 240;

pub(crate) fn overgrown(items: &[ChatItem]) -> bool {
    items.len() >= LATEST_ITEMS + ITEMS_BETWEEN_TRIMS
}

fn shown(item: &ChatItem) -> bool {
    matches!(
        item.kind,
        ItemKind::User { .. } | ItemKind::Assistant { .. } | ItemKind::Tools(_)
    )
}

fn lighten(item: &mut ChatItem) {
    if matches!(
        item.kind,
        ItemKind::User { .. } | ItemKind::Assistant { .. }
    ) {
        return;
    }
    held::empty(item);
    if let ItemKind::Tools(calls) = &mut item.kind {
        for call in calls {
            call.input = String::new();
        }
    }
}

pub(crate) fn trim(items: &mut Vec<ChatItem>, open: &mut HashMap<String, (usize, usize)>) {
    let mut stays = vec![false; items.len()];
    let newest = items.iter().enumerate().rev();
    for (at, _) in newest.filter(|(_, item)| shown(item)).take(LATEST_ITEMS) {
        stays[at] = true;
    }
    let last_reply = items
        .iter()
        .rposition(|item| matches!(item.kind, ItemKind::Assistant { .. }));
    let calls = open.values().map(|(item, _)| *item);
    for at in calls.chain(last_reply).chain(items.len().checked_sub(1)) {
        stays[at] = true;
    }
    let mut kept = 0;
    let mut moved = Vec::with_capacity(stays.len());
    for stays in &stays {
        moved.push(kept);
        kept += usize::from(*stays);
    }
    for (item, _) in open.values_mut() {
        *item = moved[*item];
    }
    let mut stays = stays.into_iter();
    items.retain(|_| stays.next().unwrap_or(true));
    items.iter_mut().for_each(lighten);
}
