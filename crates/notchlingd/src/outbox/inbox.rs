use crate::acting::Acting;
use crate::acting_ops::now_ms;
use crate::inbox_ops::{InboxOps, Responder, Why};
use crate::outbox_ops::OutboxOps;
use notchling_engine::inbox::{Action, ActionId, Item, Kind, Source, State};
use notchling_engine::outbox::{Row, State as RowState, Why as Held};
use notchling_engine::sessions::fresh::StopId;
use notchling_events::kinds::agents::OutboxThen;
use notchling_local_api::ApiError;
use notchling_locale::inbox as words;
use std::collections::HashMap;
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread::JoinHandle;
use std::time::Duration;

pub const NOTICE_AFTER_MS: i64 = 7 * 86_400_000;
pub const SWEEP_EVERY_MS: i64 = 3_600_000;
const LOOK_EVERY: Duration = Duration::from_secs(60);
const LOOK_AT_SENT_EVERY: Duration = Duration::from_secs(2);
const NAME_MAX: usize = 64;
const REASON_MAX: usize = 240;

enum Msg {
    Answer(String, ActionId),
    Stop,
}

struct Handoff {
    tx: Sender<Msg>,
    acting: Arc<Acting>,
    why: Why,
}

impl Responder for Handoff {
    fn answered(&self, item: &Item, action: ActionId) -> bool {
        if !self.acting.is_on() {
            return self.why.refuse(words::refused_acting_off());
        }
        match action {
            ActionId::Send | ActionId::Discard => self.why.done_or(
                self.tx.send(Msg::Answer(item.id.clone(), action)).is_ok(),
                words::refused_stopping(),
            ),
            _ => false,
        }
    }

    fn refusal_note(&self) -> Option<String> {
        self.why.take()
    }
}

struct Card {
    session: String,
    ids: Vec<String>,
    stop: Option<StopId>,
}

struct Sent {
    session: String,
    ids: Vec<String>,
    refused: HashMap<String, String>,
}

pub struct OutboxNotice {
    outbox: Arc<OutboxOps>,
    inbox: Arc<InboxOps>,
    noticed: Mutex<HashMap<String, Card>>,
    sent: Mutex<Vec<Sent>>,
    tx: Sender<Msg>,
    rx: Mutex<Option<Receiver<Msg>>>,
    thread: Mutex<Option<JoinHandle<()>>>,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

fn plain(text: &str) -> String {
    text.chars()
        .filter(|c| !c.is_control())
        .take(NAME_MAX)
        .collect::<String>()
        .trim()
        .to_string()
}

fn detail(count: usize, name: &str, why: Option<&str>) -> String {
    let waited = match count {
        1 => format!("1 message to {name} hasn't gone out for 7 days."),
        n => format!("{n} messages to {name} haven't gone out for 7 days."),
    };
    match why {
        Some(why) => format!("{why} {waited}"),
        None => waited,
    }
}

fn one_line(text: &str) -> String {
    let line = text
        .split(|c: char| c.is_whitespace() || c.is_control())
        .filter(|word| !word.is_empty())
        .collect::<Vec<_>>()
        .join(" ");
    match line.char_indices().nth(REASON_MAX) {
        Some((end, _)) => format!("{}…", line[..end].trim_end()),
        None => line.trim_end_matches('.').to_string(),
    }
}

fn sentence(text: &str) -> String {
    let line = one_line(text);
    match line.ends_with(['!', '?', '…']) {
        true => line,
        false => format!("{line}."),
    }
}

fn by_session(rows: Vec<Row>) -> Vec<(String, Vec<Row>)> {
    let mut groups: Vec<(String, Vec<Row>)> = Vec::new();
    for row in rows {
        match groups
            .iter_mut()
            .find(|(session, _)| *session == row.session)
        {
            Some((_, group)) => group.push(row),
            None => groups.push((row.session.clone(), vec![row])),
        }
    }
    groups
}

impl OutboxNotice {
    pub fn new(outbox: Arc<OutboxOps>, inbox: Arc<InboxOps>) -> Arc<OutboxNotice> {
        let (tx, rx) = channel();
        Arc::new(OutboxNotice {
            outbox,
            inbox,
            noticed: Mutex::new(HashMap::new()),
            sent: Mutex::new(Vec::new()),
            tx,
            rx: Mutex::new(Some(rx)),
            thread: Mutex::new(None),
        })
    }

    pub fn sweep(&self, now_ms: i64) {
        self.look(now_ms);
        let store = self.outbox.store();
        let Ok(rows) = store.unnoticed_before(now_ms - NOTICE_AFTER_MS) else {
            return;
        };
        for (session, rows) in by_session(rows) {
            let ids: Vec<String> = rows.iter().map(|r| r.id.clone()).collect();
            if store.mark_noticed(&ids, now_ms).is_err() {
                continue;
            }
            for row in &rows {
                self.outbox.emit_then(row, OutboxThen::Noticed);
            }
            self.raise(session, ids, None, now_ms);
        }
    }

    fn raise(&self, session: String, ids: Vec<String>, why: Option<&str>, now_ms: i64) {
        let (ids, replaced) = self.with_the_others(&session, ids);
        if ids.is_empty() {
            return;
        }
        let stop = self.outbox.stopped_at(&session);
        let send = match stop {
            Some(_) => notchling_locale::chat::outbox_resume_send(),
            None => "Send",
        };
        let name = self
            .outbox
            .session_name(&session)
            .map(|n| plain(&n))
            .filter(|n| !n.is_empty())
            .unwrap_or_else(|| "the session".to_string());
        let mut at = now_ms;
        while replaced.contains(&format!("outbox:{session}:{at}")) {
            at += 1;
        }
        let id = format!("outbox:{session}:{at}");
        let item = Item {
            id: id.clone(),
            kind: Kind::OutboxUnsent,
            title: "Messages Not Sent".to_string(),
            detail: detail(ids.len(), &name, why),
            source: Source {
                node: None,
                session: Some(session.clone()),
                job: None,
            },
            created_ms: now_ms,
            expires_ms: None,
            actions: vec![
                Action {
                    id: ActionId::Send,
                    label: send.to_string(),
                    primary: true,
                },
                Action {
                    id: ActionId::Discard,
                    label: "Discard".to_string(),
                    primary: false,
                },
            ],
            state: State::Open,
            answer: None,
            answered_by: None,
            seen: false,
            open: None,
            closed_ms: None,
            switch: None,
            ..Default::default()
        };
        lock(&self.noticed).insert(id, Card { session, ids, stop });
        let responder = Arc::new(Handoff {
            tx: self.tx.clone(),
            acting: self.outbox.acting().clone(),
            why: Why::default(),
        });
        self.inbox.raise(item, Some(responder));
    }

    fn with_the_others(&self, session: &str, mut ids: Vec<String>) -> (Vec<String>, Vec<String>) {
        let replaced: Vec<(String, Card)> = {
            let mut cards = lock(&self.noticed);
            let items: Vec<String> = cards
                .iter()
                .filter(|(_, card)| card.session == session)
                .map(|(item, _)| item.clone())
                .collect();
            items
                .into_iter()
                .filter_map(|item| cards.remove(&item).map(|card| (item, card)))
                .collect()
        };
        let mut withdrawn = Vec::new();
        for (item, card) in replaced {
            ids.extend(card.ids);
            self.inbox.resolve(&item, State::Withdrawn, None, None);
            withdrawn.push(item);
        }
        let Ok(rows) = self.outbox.store().list(Some(session)) else {
            return (ids, withdrawn);
        };
        let last = rows
            .iter()
            .filter(|row| ids.contains(&row.id))
            .map(|row| row.n)
            .max();
        let ids: Vec<String> = rows
            .into_iter()
            .filter(|row| {
                let held_up = row.state == RowState::Stopped && Some(row.n) < last;
                held_up || ids.contains(&row.id)
            })
            .map(|row| row.id)
            .collect();
        for sent in lock(&self.sent).iter_mut() {
            sent.ids.retain(|id| !ids.contains(id));
        }
        (ids, withdrawn)
    }

    fn look(&self, now_ms: i64) {
        self.look_at_sent(now_ms);
        self.withdraw_gone();
    }

    fn look_at_sent(&self, now_ms: i64) {
        let watched = std::mem::take(&mut *lock(&self.sent));
        for sent in watched {
            let Ok(mut rows) = self.outbox.store().list(Some(&sent.session)) else {
                lock(&self.sent).push(sent);
                continue;
            };
            rows.retain(|row| sent.ids.contains(&row.id) && row.state != RowState::InQueue);
            let failed = rows
                .iter()
                .enumerate()
                .find_map(|(at, row)| Some((at, self.trouble(row, &sent)?)));
            let Sent {
                session, refused, ..
            } = sent;
            let mut ids: Vec<String> = rows.into_iter().map(|row| row.id).collect();
            let failed = failed.map(|(at, why)| (ids.split_off(at), why));
            if !ids.is_empty() {
                lock(&self.sent).push(Sent {
                    session: session.clone(),
                    ids,
                    refused,
                });
            }
            if let Some((left, why)) = failed {
                self.raise(session, left, Some(&why), now_ms);
            }
        }
    }

    fn trouble(&self, row: &Row, sent: &Sent) -> Option<String> {
        if !self.outbox.acting().is_on() {
            return Some(words::refused_acting_off().to_string());
        }
        let said = match (row.state, self.outbox.shown(&row.id).or(row.why)) {
            (RowState::Stopped, _) => match self.outbox.stopped_at(&row.session) {
                Some(_) => words::outbox_stopped_since().to_string(),
                None => words::outbox_not_woken().to_string(),
            },
            (RowState::Gone, _) => words::outbox_gone().to_string(),
            (RowState::Box, _) => words::outbox_box().to_string(),
            (RowState::Unsure, _) => words::outbox_unsure().to_string(),
            (RowState::Waiting, Some(Held::LoginNeeded)) => words::outbox_signed_out().to_string(),
            (RowState::Waiting, Some(Held::Untrusted)) => words::outbox_untrusted().to_string(),
            (RowState::Waiting, Some(Held::Wake)) => {
                let note = self.outbox.note(&row.id).map(|note| one_line(&note));
                match note.filter(|note| !note.is_empty()) {
                    Some(note) => words::outbox_wake(&note),
                    None => words::outbox_not_woken().to_string(),
                }
            }
            _ => return None,
        };
        Some(sent.refused.get(&row.id).cloned().unwrap_or(said))
    }

    fn withdraw_gone(&self) {
        let open: Vec<(String, Vec<String>)> = lock(&self.noticed)
            .iter()
            .map(|(id, card)| (id.clone(), card.ids.clone()))
            .collect();
        for (item, ids) in open {
            let store = self.outbox.store();
            let any = ids
                .iter()
                .any(|id| matches!(store.get(id), Ok(Some(_)) | Err(_)));
            if !any {
                lock(&self.noticed).remove(&item);
                self.inbox.resolve(&item, State::Withdrawn, None, None);
            }
        }
    }

    pub fn drain(&self) {
        let mut answers = Vec::new();
        if let Some(rx) = lock(&self.rx).as_ref() {
            while let Ok(msg) = rx.try_recv() {
                answers.push(msg);
            }
        }
        for msg in answers {
            if let Msg::Answer(item, action) = msg {
                self.apply(&item, action);
            }
        }
    }

    fn apply(&self, item: &str, action: ActionId) {
        let Some(card) = lock(&self.noticed).remove(item) else {
            return;
        };
        if !self.outbox.acting().is_on() {
            self.raise_what_is_left(card, words::refused_acting_off());
            return;
        }
        match action {
            ActionId::Send => self.send(card),
            ActionId::Discard => {
                let Ok(rows) = self.outbox.store().discard_rows(&card.ids) else {
                    return;
                };
                for row in &rows {
                    self.outbox
                        .publish_removed(&row.id, &row.session, "discarded");
                    self.outbox.emit_then(row, OutboxThen::Discarded);
                }
            }
            _ => {}
        }
    }

    fn raise_what_is_left(&self, card: Card, why: &str) {
        let store = self.outbox.store();
        let left: Vec<String> = card
            .ids
            .into_iter()
            .filter(|id| matches!(store.get(id), Ok(Some(_)) | Err(_)))
            .collect();
        if !left.is_empty() {
            self.raise(card.session, left, Some(why), now_ms());
        }
    }

    fn send(&self, card: Card) {
        let stop = self.outbox.stopped_at(&card.session);
        if stop.is_some() && stop != card.stop {
            self.raise_what_is_left(card, words::outbox_stopped_since());
            return;
        }
        let mut refused = HashMap::new();
        for id in &card.ids {
            if let Err(e) = self.send_row(id, card.stop.as_ref()) {
                refused.insert(id.clone(), sentence(&e.message));
            }
        }
        lock(&self.sent).push(Sent {
            session: card.session,
            ids: card.ids,
            refused,
        });
        self.look_at_sent(now_ms());
    }

    fn send_row(&self, id: &str, stop: Option<&StopId>) -> Result<(), ApiError> {
        let Ok(Some(row)) = self.outbox.store().get(id) else {
            return Ok(());
        };
        let on_its_way = matches!(row.state, RowState::Queued | RowState::Waiting);
        let held = matches!(row.state, RowState::Box | RowState::Unsure);
        if let Some(stop) = stop.filter(|_| on_its_way || held) {
            self.outbox.wake_row(id, stop.clone())?;
        }
        let retries = row.state == RowState::Waiting && row.why == Some(Held::Retry);
        if held || retries || row.state == RowState::Stopped {
            self.outbox.resend_row(id, stop.cloned())?;
        }
        Ok(())
    }

    pub fn spawn_loop(self: &Arc<Self>) {
        let mut thread = lock(&self.thread);
        if thread.is_some() {
            return;
        }
        let Some(rx) = lock(&self.rx).take() else {
            return;
        };
        let notice = self.clone();
        *thread = std::thread::Builder::new()
            .name("notchling-outbox-notice".into())
            .spawn(move || notice.run(rx))
            .ok();
    }

    fn run(&self, rx: Receiver<Msg>) {
        let mut swept = now_ms();
        self.sweep(swept);
        loop {
            let wait = match lock(&self.sent).is_empty() {
                true => LOOK_EVERY,
                false => LOOK_AT_SENT_EVERY,
            };
            match rx.recv_timeout(wait) {
                Ok(Msg::Stop) | Err(RecvTimeoutError::Disconnected) => return,
                Ok(Msg::Answer(item, action)) => self.apply(&item, action),
                Err(RecvTimeoutError::Timeout) => {}
            }
            let now = now_ms();
            if now - swept >= SWEEP_EVERY_MS {
                swept = now;
                self.sweep(now);
            } else {
                self.look(now);
            }
        }
    }

    pub fn close(&self) {
        let _ = self.tx.send(Msg::Stop);
        let thread = lock(&self.thread).take();
        if let Some(handle) = thread {
            let _ = handle.join();
        }
    }
}

#[cfg(test)]
#[path = "inbox_tests.rs"]
mod tests;
