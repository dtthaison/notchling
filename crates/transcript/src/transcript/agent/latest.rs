use super::Parser;
use crate::transcript::conversation::held;
use crate::transcript::light::{self, REPLY_CHARS};
use crate::transcript::model::{ChatItem, Conversation, ItemKind};
use crate::transcript::tail::{Cursors, LineParser, LONG_LINE_SCAN, MAX_LINE_BYTES};
use std::sync::{Arc, OnceLock};

const ROWS: usize = 64;

#[derive(Default)]
struct Latest(Parser);

fn cut(item: &mut ChatItem) {
    let ItemKind::Assistant { text } = &mut item.kind else {
        return;
    };
    let last = text.char_indices().nth_back(REPLY_CHARS - 1);
    if let Some((start, _)) = last.filter(|(start, _)| *start > 0) {
        text.drain(..start);
        text.shrink_to_fit();
    }
}

impl Latest {
    fn trim(&mut self) {
        light::trim(&mut self.0.items, &mut self.0.open_calls);
        let newest_first = self.0.items.iter_mut().rev();
        newest_first
            .filter(|item| matches!(item.kind, ItemKind::Assistant { .. }))
            .skip(1)
            .for_each(cut);
    }

    fn hand_over(&mut self) -> Conversation {
        self.trim();
        self.0.hand_over()
    }
}

impl LineParser for Latest {
    fn consume(&mut self, line: &[u8]) {
        LineParser::consume(&mut self.0, line);
        if light::overgrown(&self.0.items) {
            self.trim();
        }
    }
}

fn cursors() -> &'static Cursors<Latest, Arc<Conversation>> {
    static CURSORS: OnceLock<Cursors<Latest, Arc<Conversation>>> = OnceLock::new();
    CURSORS.get_or_init(|| {
        Cursors::chat_handing_over(
            ROWS,
            |p: &mut Latest| Arc::new(p.hand_over()),
            |p, kept| p.0.take_back(held::items(kept)),
        )
        .skipping_lines_over(MAX_LINE_BYTES, LONG_LINE_SCAN)
        .weighing(usize::MAX, held::bytes)
    })
}

pub(super) fn held() -> (usize, usize) {
    cursors().held()
}

pub fn latest(path: &str) -> Arc<Conversation> {
    cursors().read(path).unwrap_or_default()
}
