use super::compact::estimate;
use super::{Event, Outcome, Session, Stop, MAX_STEPS};
use crate::provider::{Completion, Message, Role};
use crate::transcript::Line;
use crate::words;

pub const LENGTH_NOTE: &str = "too_long";
const EMPTY_MAX: u32 = 3;
const ROOM_TRIES: u32 = 2;
const WINDOW_MIN: u64 = 1024;
const GUESS_FROM: u64 = 8192;

#[derive(Default)]
pub(super) struct Slips {
    empty: u32,
    room: u32,
    whole: bool,
}

pub(super) enum Empty {
    No,
    Again,
    GivenUp,
}

impl Slips {
    pub(super) fn nudge(&self, messages: &mut Vec<Message>) {
        if self.empty > 1 {
            let text = words::empty_answer_nudge();
            messages.push(Message::new(Role::User, text));
        }
    }

    pub(super) fn too_long(&self, message: String) -> String {
        match self.room {
            0 => message,
            _ if self.whole => words::nothing_to_shorten(&message),
            _ => words::still_too_long(&message),
        }
    }
}

fn silent(finish: &str) -> Option<&'static str> {
    match finish {
        "length" => Some(words::empty_at_length()),
        "content_filter" => Some(words::empty_filtered()),
        _ => None,
    }
}

impl Session<'_> {
    pub(super) fn new_model(&mut self) {
        self.marks_end = false;
        self.told_no_end = false;
        if let Some(window) = self.history.full.take() {
            self.config.window = window;
        }
    }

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
        let reason = silent(&completion.finish);
        let steps_left = out.steps < self.config.max_steps.min(MAX_STEPS);
        if reason.is_none() && steps_left && slips.empty < EMPTY_MAX {
            return Empty::Again;
        }
        out.stop = Stop::Error;
        out.error = Some(match reason {
            Some(reason) => reason.to_string(),
            None => words::empty_answer(slips.empty),
        });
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
        self.history.summary_failed = false;
        let request = self.request();
        let asked = self.config.window;
        let used = self.context_usage(&request).used;
        let guess = (used >= GUESS_FROM).then_some(used * 3 / 4);
        let limit = limit.filter(|limit| *limit >= WINDOW_MIN).or(guess);
        let window = limit.map_or(asked, |limit| limit.min(asked));
        let most = (window / 2) as usize / 4usize.pow(slips.room - 1);
        let dir = self.spill_dir();
        if !self.history.shrink(most, &dir) && !self.history.can_summarize(window) {
            slips.whole = slips.room == 1;
            return false;
        }
        self.history.full.get_or_insert(asked);
        self.config.window = window;
        let (before, after) = (estimate(&request).max(1), estimate(&self.request()));
        let real = match slips.room {
            1 => after * before.max(window) / before,
            _ => after.max(window),
        };
        self.history.observe(after, real);
        if slips.room == 1 {
            let text = words::too_long_shortens();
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
