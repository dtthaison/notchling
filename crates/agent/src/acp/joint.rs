use super::prompter::{take_heard, AcpPrompter, Heard};
use crate::permission::{Answer, Asking, Prompter};
use notchling_engine::tools::acp::Connection;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::channel;
use std::sync::{Arc, Mutex};

pub(super) struct Far {
    pub(super) prompter: Arc<AcpPrompter>,
    pub(super) conn: Connection,
    pub(super) gated: Arc<AtomicBool>,
}

enum Side<T> {
    Here(T),
    There(Option<Heard>, T),
}

pub(super) type Slot = Arc<Mutex<Option<Far>>>;

pub(super) struct Joint {
    terminal: Arc<dyn Prompter>,
    slot: Slot,
    hush: Box<dyn Fn(bool) + Send + Sync>,
    note: Box<dyn Fn(&str) + Send + Sync>,
    pub(super) settled: Arc<AtomicBool>,
}

impl Joint {
    pub(super) fn new(
        terminal: Arc<dyn Prompter>,
        slot: Slot,
        settled: Arc<AtomicBool>,
        hush: Box<dyn Fn(bool) + Send + Sync>,
        note: Box<dyn Fn(&str) + Send + Sync>,
    ) -> Joint {
        Joint {
            terminal,
            slot,
            hush,
            note,
            settled,
        }
    }

    fn remote(&self) -> Option<Arc<AcpPrompter>> {
        let slot = self.slot.lock().unwrap_or_else(|e| e.into_inner());
        slot.as_ref().map(|r| r.prompter.clone())
    }

    fn race<T: Send>(&self, ask: &(dyn Fn(&dyn Prompter) -> T + Sync)) -> Option<T> {
        let Some(remote) = self.remote() else {
            return Some(ask(self.terminal.as_ref()));
        };
        self.settled.store(false, Ordering::SeqCst);
        let (tx, rx) = channel::<Side<T>>();
        let terminal = self.terminal.as_ref();
        let won = std::thread::scope(|scope| {
            let local = tx.clone();
            scope.spawn(move || {
                let _ = local.send(Side::Here(ask(terminal)));
            });
            let far = tx;
            let asked = remote.as_ref();
            scope.spawn(move || {
                let _ = take_heard();
                let answer = ask(asked);
                let _ = far.send(Side::There(take_heard(), answer));
            });
            let won = loop {
                match rx.recv() {
                    Ok(Side::There(None, _)) => {}
                    Ok(Side::There(Some(_), answer)) => break Some((true, answer)),
                    Ok(Side::Here(answer)) => break Some((false, answer)),
                    Err(_) => break None,
                }
            };
            self.settled.store(true, Ordering::SeqCst);
            if matches!(won, Some((true, _))) {
                (self.hush)(true);
                (self.note)("Answered from Chat.");
            }
            won
        });
        if matches!(won, Some((false, _))) {
            while let Ok(late) = rx.try_recv() {
                if let Side::There(Some(heard), _) = late {
                    remote.overruled(&heard);
                }
            }
        }
        (self.hush)(false);
        won.map(|(_, answer)| answer)
    }
}

impl Prompter for Joint {
    fn confirm(&self, tool: &str, detail: &str) -> Answer {
        self.confirm_with_always(tool, detail, false)
    }

    fn at_call(&self, call: &str) {
        self.terminal.at_call(call);
        if let Some(remote) = self.remote() {
            remote.at_call(call);
        }
    }

    fn confirm_call(&self, asking: &Asking) -> Answer {
        self.race(&|prompter| prompter.confirm_call(asking))
            .unwrap_or(Answer::No)
    }

    fn confirm_with_always(&self, tool: &str, detail: &str, always: bool) -> Answer {
        self.race(&|prompter| prompter.confirm_with_always(tool, detail, always))
            .unwrap_or(Answer::No)
    }

    fn ask(&self, question: &str, options: &[String]) -> Option<String> {
        self.race(&|prompter| prompter.ask(question, options))
            .flatten()
    }

    fn turn_gate(
        &self,
        end: &notchling_engine::checks::turn_gate::TurnEnd,
    ) -> Option<notchling_engine::checks::turn_gate::TurnVerdict> {
        let remote = {
            let slot = self.slot.lock().unwrap_or_else(|e| e.into_inner());
            slot.as_ref()
                .filter(|far| far.gated.load(Ordering::SeqCst))
                .map(|far| far.prompter.clone())
        };
        remote.and_then(|remote| remote.turn_gate(end))
    }
}

#[cfg(test)]
#[path = "joint_tests.rs"]
mod tests;
