use super::{now_ms, Event, Session};
use crate::provider::{ChatRequest, Completion, Delta, ProviderError};
use crate::transcript::{Line, Shared};
use std::sync::atomic::AtomicBool;
use std::sync::Arc;

pub const BUSY_NOTE: &str = "busy";

pub(super) fn busy_note(writer: Option<&Shared>, failed: &mut bool, on: &mut dyn FnMut(Event)) {
    let text = crate::words::endpoint_busy();
    let line = Line::Note {
        kind: BUSY_NOTE.into(),
        text: text.into(),
    };
    if writer.is_some_and(|writer| writer.append(now_ms(), line).is_err()) {
        *failed = true;
    }
    on(Event::Note {
        kind: BUSY_NOTE,
        text,
    });
}

impl Session<'_> {
    pub(super) fn heed_busy(&mut self, delta: Delta, on: &mut dyn FnMut(Event)) {
        if let Delta::Busy { say, so_far, .. } = delta {
            self.waited = so_far;
            if say {
                busy_note(self.writer.as_ref(), &mut self.transcript_failed, on);
            }
        }
    }

    pub(super) fn ask_model(
        &mut self,
        request: &ChatRequest,
        cancel: &Arc<AtomicBool>,
        shown: &mut String,
        on: &mut dyn FnMut(Event),
    ) -> Result<Completion, ProviderError> {
        let provider = self.provider;
        let masker = self.masker.clone();
        let mut stream = masker.stream();
        let result = provider.complete(request, cancel, &mut |delta| match delta {
            Delta::Text(t) => {
                let safe = stream.push(&t);
                shown.push_str(&safe);
                if !safe.is_empty() {
                    on(Event::Text(&safe));
                }
            }
            Delta::Reasoning(t) => on(Event::Reasoning(&masker.mask(&t))),
            busy => self.heed_busy(busy, on),
        });
        let tail = stream.finish();
        if !tail.is_empty() {
            shown.push_str(&tail);
            on(Event::Text(&tail));
        }
        result
    }
}
