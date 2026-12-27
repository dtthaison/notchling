use crate::fit::shortened;
use crate::framing::{encode_event, MAX_LINE};
use serde_json::{json, Map, Value};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{sync_channel, Receiver, SyncSender};
use std::sync::Arc;

pub(crate) type Line = Arc<Vec<u8>>;

const FEWEST_WAITING: usize = 64;

#[derive(Clone)]
pub(crate) struct Outgoing {
    tx: SyncSender<Line>,
    waiting: Arc<AtomicUsize>,
    most: usize,
}

pub(crate) struct Lines {
    rx: Receiver<Line>,
    waiting: Arc<AtomicUsize>,
}

impl Outgoing {
    pub(crate) fn new(queue: usize) -> (Outgoing, Lines) {
        let (tx, rx) = sync_channel(queue);
        let waiting = Arc::new(AtomicUsize::new(0));
        let lines = Lines {
            rx,
            waiting: waiting.clone(),
        };
        let most = queue.max(FEWEST_WAITING).saturating_mul(MAX_LINE);
        (Outgoing { tx, waiting, most }, lines)
    }

    fn counted(&self, line: Line, put: impl FnOnce(Line) -> bool) -> bool {
        let length = line.len();
        let before = self.waiting.fetch_add(length, Ordering::SeqCst);
        let sent = before.saturating_add(length) <= self.most && put(line);
        if !sent {
            self.waiting.fetch_sub(length, Ordering::SeqCst);
        }
        sent
    }

    pub(crate) fn send(&self, line: Vec<u8>) -> bool {
        self.counted(Arc::new(line), |line| self.tx.send(line).is_ok())
    }

    pub(crate) fn offer(&self, line: Line) -> bool {
        self.counted(line, |line| self.tx.try_send(line).is_ok())
    }
}

impl Lines {
    pub(crate) fn write_each<E>(
        self,
        mut write: impl FnMut(&[u8]) -> Result<(), E>,
    ) -> Result<(), E> {
        for line in self.rx {
            write(&line)?;
            self.waiting.fetch_sub(line.len(), Ordering::SeqCst);
        }
        Ok(())
    }
}

pub(crate) struct EventLines<'a> {
    event: &'a str,
    data: &'a Value,
    whole: Option<Line>,
    short: Vec<(usize, Option<Line>)>,
}

impl<'a> EventLines<'a> {
    pub(crate) fn new(event: &'a str, data: &'a Value) -> EventLines<'a> {
        EventLines {
            event,
            data,
            whole: encode_event(event, data).map(Arc::new),
            short: Vec::new(),
        }
    }

    pub(crate) fn within(&mut self, max: usize) -> Option<Line> {
        let whole = self.whole.as_ref()?;
        if whole.len() <= max + 1 {
            return Some(whole.clone());
        }
        if let Some((_, line)) = self.short.iter().find(|(at, _)| *at == max) {
            return line.clone();
        }
        let line = self.shorter(max);
        self.short.push((max, line.clone()));
        line
    }

    fn shorter(&self, max: usize) -> Option<Line> {
        let head = Map::from_iter([("event".to_owned(), json!(self.event))]);
        let mut line = shortened(self.event, &head, "data", self.data, max)?;
        line.push(b'\n');
        Some(Arc::new(line))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_waits_is_bounded_in_bytes_and_shared_between_clients() {
        let (out, lines) = Outgoing::new(256);
        let line: Line = Arc::new(vec![b'x'; 16 * MAX_LINE]);
        let sent = (0..32).filter(|_| out.offer(line.clone())).count();
        assert_eq!(sent, 16, "256 MiB wait at most");
        assert_eq!(Arc::strong_count(&line), 17, "one buffer for all of them");
        let mut written = 0;
        let stopped = lines.write_each(|_| {
            written += 1;
            match written {
                16 => Err(()),
                _ => Ok(()),
            }
        });
        assert_eq!((stopped, written), (Err(()), 16));
        assert!(!out.offer(line), "the writer is gone");
    }

    #[test]
    fn a_short_queue_still_takes_the_longest_line() {
        let (out, lines) = Outgoing::new(1);
        assert!(out.send(vec![b'x'; crate::framing::MAX_LONG_LINE]));
        assert!(!out.offer(Arc::new(vec![b'x'])), "one line at a time");
        drop(out);
        assert_eq!(lines.write_each(|_| Ok::<(), ()>(())), Ok(()));
    }

    #[test]
    fn a_change_is_encoded_once_for_each_length() {
        let rows: Vec<Value> = (0..100)
            .map(|n| json!({"id": n.to_string(), "group": "completed", "sinceMs": n}))
            .collect();
        let data = Value::Array(rows);
        let mut lines = EventLines::new("sessions.changed", &data);
        let whole = lines.within(1 << 20).unwrap();
        assert!(Arc::ptr_eq(&whole, &lines.within(1 << 24).unwrap()));
        assert!(Arc::ptr_eq(&whole, &lines.within(whole.len() - 1).unwrap()));
        let short = lines.within(whole.len() - 2).unwrap();
        assert!(short.len() < whole.len());
        assert!(Arc::ptr_eq(&short, &lines.within(whole.len() - 2).unwrap()));
        let shorter = lines.within(1_000).unwrap();
        assert!(shorter.len() <= 1_001);
        assert_eq!(lines.short.len(), 2);
        let mut other = EventLines::new("inbox.changed", &data);
        assert!(other.within(1_000).is_none());
    }
}
