use super::{fork, Parser};
use crate::transcript::conversation::held;
use crate::transcript::light;
use crate::transcript::model::Conversation;
use crate::transcript::tail::{Cursors, LineParser, CHAT_TAIL_BYTES, LONG_LINE_SCAN};
use std::sync::{Arc, OnceLock};

const CONVERSATIONS: usize = 30;

#[derive(Default)]
struct Latest(Parser);

impl Latest {
    fn trim(&mut self) {
        light::trim(&mut self.0.items, &mut self.0.open_calls);
    }

    fn hand_over(&mut self) -> Conversation {
        self.trim();
        self.0.hand_over()
    }
}

impl LineParser for Latest {
    fn consume(&mut self, line: &[u8]) {
        self.0.consume(line);
        if light::overgrown(&self.0.items) {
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
        .weighing(usize::MAX, held::bytes)
    })
}

pub(super) fn held() -> (usize, usize) {
    cursors().held()
}

pub(super) fn goes_on_in(from: &str, to: &str) {
    cursors().goes_on_in(from, to);
}

pub fn latest(path: &str) -> Arc<Conversation> {
    cursors().read(path).unwrap_or_default()
}
