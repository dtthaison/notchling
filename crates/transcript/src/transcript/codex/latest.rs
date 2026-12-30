use super::{fork, Parser};
use crate::transcript::conversation::held;
use crate::transcript::model::{ChatItem, Conversation, ItemKind};
use crate::transcript::tail::{Cursors, LineParser, CHAT_TAIL_BYTES, LONG_LINE_SCAN};
use std::sync::{Arc, OnceLock};

pub const LATEST_ITEMS: usize = 60;

const ITEMS_BETWEEN_TRIMS: usize = 240;

const CONVERSATIONS: usize = 30;

#[derive(Default)]
struct Latest(Parser);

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

impl Latest {
    fn trim(&mut self) {
        let items = &mut self.0.items;
        let mut stays = vec![false; items.len()];
        let newest = items.iter().enumerate().rev();
        for (at, _) in newest.filter(|(_, item)| shown(item)).take(LATEST_ITEMS) {
            stays[at] = true;
        }
        let last_reply = items
            .iter()
            .rposition(|item| matches!(item.kind, ItemKind::Assistant { .. }));
        let open = self.0.open_calls.values().map(|(item, _)| *item);
        for at in open.chain(last_reply).chain(items.len().checked_sub(1)) {
            stays[at] = true;
        }
        let mut kept = 0;
        let mut moved = Vec::with_capacity(stays.len());
        for stays in &stays {
            moved.push(kept);
            kept += usize::from(*stays);
        }
        for (item, _) in self.0.open_calls.values_mut() {
            *item = moved[*item];
        }
        let mut stays = stays.into_iter();
        items.retain(|_| stays.next().unwrap_or(true));
        items.iter_mut().for_each(lighten);
    }

    fn hand_over(&mut self) -> Conversation {
        self.trim();
        self.0.hand_over()
    }
}

impl LineParser for Latest {
    fn consume(&mut self, line: &[u8]) {
        self.0.consume(line);
        if self.0.items.len() >= LATEST_ITEMS + ITEMS_BETWEEN_TRIMS {
            self.trim();
        }
    }
}

fn cursors() -> &'static Cursors<Latest, Arc<Conversation>> {
    static CURSORS: OnceLock<Cursors<Latest, Arc<Conversation>>> = OnceLock::new();
    CURSORS.get_or_init(|| {
        Cursors::handing_over(
            CHAT_TAIL_BYTES,
            CONVERSATIONS,
            |p: &mut Latest| Arc::new(p.hand_over()),
            |p, kept| p.0.take_back(held::items(kept)),
        )
        .long_lines_free(LONG_LINE_SCAN)
        .floor(fork::own_start)
        .going_elsewhere()
    })
}

pub(super) fn goes_on_in(from: &str, to: &str) {
    cursors().goes_on_in(from, to);
}

pub fn latest(path: &str) -> Arc<Conversation> {
    cursors().read(path).unwrap_or_default()
}
