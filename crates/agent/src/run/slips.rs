use super::compact::estimate;
use super::{Event, Outcome, Session, Stop};
use crate::provider::{Completion, Message, Role};
use crate::transcript::Line;

pub const LENGTH_NOTE: &str = "too_long";
const EMPTY_MAX: u32 = 3;
const ROOM_TRIES: u32 = 2;
const WINDOW_MIN: u64 = 1024;
const GUESS_FROM: u64 = 8192;

#[derive(Default)]
pub(super) struct Slips {
    empty: u32,
    room: u32,
}

pub(super) enum Empty {
    No,
    Again,
    GivenUp,
}

impl Slips {
    pub(super) fn nudge(&self, messages: &mut Vec<Message>) {
        if self.empty > 1 {
            let text = crate::words::empty_answer_nudge();
            messages.push(Message::new(Role::User, text));
        }
    }

    pub(super) fn too_long(&self, message: String) -> String {
        match self.room {
            0 => message,
            _ => crate::words::still_too_long(&message),
        }
    }
}

impl Session<'_> {
    pub(super) fn empty_answer(
        &mut self,
        slips: &mut Slips,
        completion: &Completion,
        turn: u32,
        out: &mut Outcome,
        on: &mut dyn FnMut(Event),
    ) -> Empty {
        let nothing = completion.text.trim().is_empty() && completion.tool_calls.is_empty();
        if !nothing || self.input.isolated {
            slips.empty = 0;
            return Empty::No;
        }
        slips.empty += 1;
        if let Some(usage) = &completion.usage {
            self.count_usage(turn, usage, out, on);
        }
        if slips.empty < EMPTY_MAX {
            return Empty::Again;
        }
        out.stop = Stop::Error;
        out.error = Some(crate::words::empty_answer(EMPTY_MAX));
        Empty::GivenUp
    }

    pub(super) fn make_room(
        &mut self,
        slips: &mut Slips,
        limit: Option<u64>,
        on: &mut dyn FnMut(Event),
    ) -> bool {
        if self.input.isolated || slips.room >= ROOM_TRIES {
            return false;
        }
        slips.room += 1;
        let request = self.request();
        let known = self.config.window;
        let used = self.context_usage(&request).used;
        let guess = (used >= GUESS_FROM).then_some(used * 3 / 4);
        let window = limit.filter(|limit| *limit >= WINDOW_MIN).or(guess);
        self.config.window = window.map_or(known, |window| window.min(known));
        let window = self.config.window;
        self.history.observe(estimate(&request), window);
        let most = (window / 2) as usize / 4usize.pow(slips.room - 1);
        let dir = self.spill_dir();
        self.history.shrink_results(most, &dir);
        if slips.room == 1 {
            let text = crate::words::too_long_shortens();
            self.log(Line::Note {
                kind: LENGTH_NOTE.into(),
                text: text.into(),
            });
            on(Event::Note {
                kind: LENGTH_NOTE,
                text,
            });
        }
        true
    }
}
