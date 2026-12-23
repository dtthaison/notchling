use super::{Event, Outcome, Session};
use crate::provider::{Completion, Message, ProviderError, Role, CUT};
use crate::transcript::Line;
use notchling_engine::control::network;
use notchling_engine::settings::Settings;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

pub const NETWORK_SOURCE: &str = "network";
pub const NETWORK_NOTE: &str = "network";
pub const NO_END_NOTE: &str = "no_end_mark";
const NO_END: &str = "The answer was cut: the server closed the connection before the end";
const LOOK: Duration = Duration::from_millis(100);

#[derive(Clone, Debug)]
pub struct NetworkWaits {
    pub delays: Vec<Duration>,
    pub first_answer: Duration,
    pub later: Duration,
    pub cuts: u32,
}

impl Default for NetworkWaits {
    fn default() -> NetworkWaits {
        NetworkWaits {
            delays: [1, 2, 4, 8, 15, 30].map(Duration::from_secs).to_vec(),
            first_answer: Duration::from_secs(2 * 60),
            later: Duration::from_secs(30 * 60),
            cuts: 3,
        }
    }
}

impl NetworkWaits {
    pub fn none() -> NetworkWaits {
        NetworkWaits {
            delays: Vec::new(),
            first_answer: Duration::ZERO,
            later: Duration::ZERO,
            cuts: 0,
        }
    }

    pub fn from_settings(data: Option<&Path>) -> NetworkWaits {
        let off = data
            .and_then(|data| Settings::open(&data.join("settings.json")).ok())
            .is_some_and(|settings| !network::enabled(&settings));
        match off {
            true => NetworkWaits::none(),
            false => NetworkWaits::default(),
        }
    }
}

#[derive(Default)]
pub(super) struct Outage {
    since: Option<Instant>,
    tries: usize,
    cuts: u32,
    continued: u32,
    mid_answer: bool,
    kept: String,
}

impl Outage {
    pub(super) fn over(&mut self) {
        self.since = None;
        self.tries = 0;
        self.cuts = 0;
        self.mid_answer = false;
    }

    pub(super) fn cut_mid_answer(&mut self, shown: &str) {
        self.mid_answer = true;
        self.kept.push_str(shown);
    }

    pub(super) fn take_kept(&mut self) -> String {
        std::mem::take(&mut self.kept)
    }

    pub(super) fn ask_to_go_on(&self, messages: &mut Vec<Message>) -> bool {
        let asks = self.mid_answer
            && messages
                .last()
                .is_some_and(|last| last.role == Role::Assistant);
        if asks {
            messages.push(Message::new(Role::User, crate::words::network_continue()));
        }
        asks
    }
}

impl<'a> Session<'a> {
    pub fn with_network_waits(mut self, waits: NetworkWaits) -> Session<'a> {
        self.network = waits;
        self
    }

    pub(super) fn wait_for_network(
        &mut self,
        outage: &mut Outage,
        error: &ProviderError,
        cancel: &AtomicBool,
        on: &mut dyn FnMut(Event),
    ) -> bool {
        match error {
            ProviderError::Unreachable(_) => {}
            ProviderError::Cut(_) => {
                outage.cuts += 1;
                if outage.cuts > self.network.cuts {
                    return false;
                }
            }
            _ => return false,
        }
        let limit = match self.reached {
            true => self.network.later,
            false => self.network.first_answer,
        };
        let since = *outage.since.get_or_insert_with(Instant::now);
        let last = self.network.delays.len().saturating_sub(1);
        let delay = self.network.delays.get(outage.tries.min(last));
        let delay = delay.copied().unwrap_or(LOOK);
        if since.elapsed() + delay > limit {
            return false;
        }
        if outage.tries == 0 {
            let text = crate::words::network_waiting();
            self.log(Line::Note {
                kind: NETWORK_NOTE.into(),
                text: text.into(),
            });
            on(Event::Note {
                kind: NETWORK_NOTE,
                text,
            });
        }
        outage.tries += 1;
        let end = Instant::now() + delay;
        while !cancel.load(Ordering::SeqCst) {
            let left = end.saturating_duration_since(Instant::now());
            if left.is_zero() {
                break;
            }
            std::thread::sleep(left.min(LOOK));
        }
        true
    }

    pub(super) fn cut_short(&self, completion: &Completion) -> bool {
        let nothing = completion.text.is_empty()
            && completion.reasoning.is_empty()
            && completion.tool_calls.is_empty();
        completion.finish == CUT && (nothing || completion.marks_end || self.marks_end)
    }

    pub(super) fn whole_answer(
        &mut self,
        completion: Completion,
        turn: u32,
        out: &mut Outcome,
        on: &mut dyn FnMut(Event),
    ) -> Result<Completion, ProviderError> {
        if completion.finish != CUT {
            self.marks_end = true;
        }
        let goes_on = completion.tool_calls.is_empty() && !self.input.isolated;
        if !goes_on || !self.cut_short(&completion) {
            return Ok(completion);
        }
        if let Some(usage) = &completion.usage {
            self.count_usage(turn, usage, out, on);
        }
        Err(ProviderError::Cut(NO_END.into()))
    }

    pub(super) fn say_no_end(&mut self, on: &mut dyn FnMut(Event)) {
        if std::mem::replace(&mut self.told_no_end, true) {
            return;
        }
        let text = crate::words::no_end_mark();
        self.log(Line::Note {
            kind: NO_END_NOTE.into(),
            text: text.into(),
        });
        on(Event::Note {
            kind: NO_END_NOTE,
            text,
        });
    }

    pub(super) fn keep_go_on(&mut self, turn: u32, outage: &mut Outage) {
        outage.continued += 1;
        let text = crate::words::network_continue();
        let id = format!("u{turn}-network{}", outage.continued);
        self.log(Line::User {
            id: id.clone(),
            text: text.to_string(),
            attachments: Vec::new(),
            source: NETWORK_SOURCE.to_string(),
            outbox: None,
        });
        self.history
            .push(Message::new(Role::User, text), Some(id), turn);
    }
}
