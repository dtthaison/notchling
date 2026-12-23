use super::{Event, Session};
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

#[derive(Clone, Copy, Default)]
pub(super) enum EndMarks {
    #[default]
    Unknown,
    Sent,
    Missed,
    Never,
}

#[derive(Default)]
pub(super) struct Outage {
    since: Option<Instant>,
    tries: usize,
    cuts: u32,
    continued: u32,
    mid_answer: bool,
}

impl Outage {
    pub(super) fn over(&mut self) {
        self.since = None;
        self.tries = 0;
        self.cuts = 0;
        self.mid_answer = false;
    }

    pub(super) fn cut_mid_answer(&mut self) {
        self.mid_answer = true;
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

    pub(super) fn whole_answer(
        &mut self,
        completion: Completion,
        on: &mut dyn FnMut(Event),
    ) -> Result<Completion, ProviderError> {
        if completion.finish != CUT {
            self.end_marks = EndMarks::Sent;
            return Ok(completion);
        }
        if !completion.tool_calls.is_empty() || self.input.isolated {
            return Ok(completion);
        }
        match self.end_marks {
            EndMarks::Never => return Ok(completion),
            EndMarks::Sent => return Err(ProviderError::Cut(NO_END.into())),
            EndMarks::Unknown if self.network.cuts > 0 => {
                self.end_marks = EndMarks::Missed;
                return Err(ProviderError::Cut(NO_END.into()));
            }
            EndMarks::Unknown | EndMarks::Missed => {}
        }
        self.end_marks = EndMarks::Never;
        let text = crate::words::no_end_mark();
        self.log(Line::Note {
            kind: NO_END_NOTE.into(),
            text: text.into(),
        });
        on(Event::Note {
            kind: NO_END_NOTE,
            text,
        });
        Ok(completion)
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
