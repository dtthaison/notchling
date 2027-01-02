use crate::acting::Acting;
use crate::acting_ops::now_ms;
use crate::inbox_ops::{InboxOps, Responder, Why};
use crate::outbox_ops::{passing_refusal, OutboxOps, Press};
use notchling_engine::inbox::{Action, ActionId, Item, Kind, Source, State};
use notchling_engine::outbox::{Row, Standing, State as RowState, Why as Held};
use notchling_engine::sessions::fresh::StopId;
use notchling_events::kinds::agents::OutboxThen;
use notchling_local_api::ApiError;
use notchling_locale::inbox as words;
use std::collections::HashMap;
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread::JoinHandle;
use std::time::Duration;

#[path = "inbox_card.rs"]
mod card;
use card::{never_moves, still_queued, with_those_ahead, Card, Tally};

pub const NOTICE_AFTER_MS: i64 = 7 * 86_400_000;
pub const SWEEP_EVERY_MS: i64 = 3_600_000;
const LOOK_EVERY: Duration = Duration::from_secs(60);
const LOOK_AT_SENT_EVERY: Duration = Duration::from_secs(2);
const NAME_MAX: usize = 64;
const REASON_MAX: usize = 240;
const TRIES_BEFORE_THE_CARD: u32 = 3;
const WATCH_FOR_MS: i64 = 30 * 60_000;
const ONE_LOOK_MS: i64 = 60_000;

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

struct Sent {
    session: String,
    ids: Vec<String>,
    stop: Option<StopId>,
    waited_ms: i64,
    looked_ms: Option<i64>,
}

impl Sent {
    fn new(session: String, ids: Vec<String>, stop: Option<StopId>) -> Sent {
        Sent {
            session,
            ids,
            stop,
            waited_ms: 0,
            looked_ms: None,
        }
    }

    fn waited_too_long(&mut self, waiting: bool, now_ms: i64) -> bool {
        let since = self.looked_ms.replace(now_ms).unwrap_or(now_ms);
        if waiting {
            self.waited_ms += (now_ms - since).clamp(0, ONE_LOOK_MS);
        }
        self.waited_ms >= WATCH_FOR_MS
    }
}

enum Fate {
    Going,
    Left(Option<String>),
    Stuck(Option<String>),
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
        let Ok(rows) = self.outbox.store().list(Some(&session)) else {
            lock(&self.sent).push(Sent::new(session, ids, None));
            return;
        };
        let (ids, replaced) = self.with_the_others(&session, ids);
        let stop = self.outbox.stopped_at(&session);
        let rows = with_those_ahead(rows, &ids, |row| {
            card::blocks(row) || (stop.is_some() && card::on_its_way(row))
        });
        if rows.is_empty() {
            return;
        }
        for sent in lock(&self.sent).iter_mut() {
            sent.ids.retain(|id| rows.iter().all(|row| row.id != *id));
        }
        let tally = Tally::of(&rows, now_ms);
        let why = why.or_else(|| card::reason(&rows, now_ms));
        let label = match stop {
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
        let send = tally.sends.then(|| Action {
            id: ActionId::Send,
            label: label.to_string(),
            primary: true,
        });
        let discard = Action {
            id: ActionId::Discard,
            label: "Discard".to_string(),
            primary: false,
        };
        let item = Item {
            id: id.clone(),
            kind: Kind::OutboxUnsent,
            title: "Messages Not Sent".to_string(),
            detail: tally.says(&name, why),
            source: Source {
                node: None,
                session: Some(session.clone()),
                job: None,
            },
            created_ms: now_ms,
            expires_ms: None,
            actions: send.into_iter().chain([discard]).collect(),
            state: State::Open,
            answer: None,
            answered_by: None,
            seen: false,
            open: None,
            closed_ms: None,
            switch: None,
            ..Default::default()
        };
        let card = Card {
            session,
            shown: rows.iter().map(|r| (r.id.clone(), r.digest())).collect(),
            stop,
            sends: tally.sends,
        };
        lock(&self.noticed).insert(id, card);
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
            ids.extend(card.ids());
            self.inbox.resolve(&item, State::Withdrawn, None, None);
            withdrawn.push(item);
        }
        (ids, withdrawn)
    }

    fn look(&self, now_ms: i64) {
        self.look_at_sent(now_ms, None);
        self.withdraw_gone();
        self.offer_send_again(now_ms);
    }

    fn look_at_sent(&self, now_ms: i64, pressed: Option<&HashMap<String, String>>) {
        let watched = std::mem::take(&mut *lock(&self.sent));
        for mut sent in watched {
            let Ok(mut rows) = self.outbox.store().list(Some(&sent.session)) else {
                lock(&self.sent).push(sent);
                continue;
            };
            rows.retain(|row| sent.ids.contains(&row.id));
            card::by_place(&mut rows);
            let (mut going, mut back) = (Vec::new(), Vec::new());
            let (mut why, mut held_up, mut in_turn) = (None, false, false);
            for row in rows {
                if held_up {
                    back.push(row.id);
                    continue;
                }
                match self.fate(&row, &sent, pressed, now_ms) {
                    Fate::Going => {
                        in_turn |= going.is_empty() && card::takes_its_turn(&row);
                        going.push(row.id);
                    }
                    Fate::Left(said) => {
                        why = why.or(said);
                        back.push(row.id);
                    }
                    Fate::Stuck(said) => {
                        (why, held_up) = (said.or(why), true);
                        back.push(row.id);
                    }
                }
            }
            let watched = pressed.is_none() && !going.is_empty();
            if watched && sent.waited_too_long(!in_turn, now_ms) {
                back.append(&mut going);
                why.get_or_insert_with(|| words::outbox_still_waiting().to_string());
            }
            let session = sent.session.clone();
            if !going.is_empty() {
                sent.ids = going;
                lock(&self.sent).push(sent);
            }
            if !back.is_empty() {
                self.raise(session, back, why.as_deref(), now_ms);
            }
        }
    }

    fn fate(
        &self,
        row: &Row,
        sent: &Sent,
        pressed: Option<&HashMap<String, String>>,
        now_ms: i64,
    ) -> Fate {
        let standing = row.standing(now_ms);
        if standing == Standing::InQueue {
            return Fate::Going;
        }
        if !self.outbox.acting().is_on() {
            return Fate::Stuck(Some(words::refused_acting_off().to_string()));
        }
        if standing == Standing::Held {
            return match pressed {
                Some(_) => Fate::Stuck(Some(words::outbox_editing().to_string())),
                None => Fate::Going,
            };
        }
        let refused = pressed.and_then(|refused| refused.get(&row.id));
        let stopped = || self.outbox.stopped_at(&row.session);
        let note = || {
            let note = self.outbox.note(&row.id).map(|note| one_line(&note));
            note.filter(|note| !note.is_empty())
        };
        let said = match (row.state, self.outbox.shown(&row.id).or(row.why)) {
            (RowState::Unsure, _) => {
                let unread = || refused.map_or(words::outbox_not_read(), String::as_str);
                let said = (standing == Standing::NotSent).then(|| unread().to_string());
                return match refused.is_some() || card::stays_in_front(row) {
                    true => Fate::Stuck(said),
                    false => Fate::Left(said),
                };
            }
            (RowState::Stopped, _) => match stopped() {
                Some(now) if Some(&now) != sent.stop.as_ref() => {
                    words::outbox_stopped_since().to_string()
                }
                _ => words::outbox_not_woken().to_string(),
            },
            (RowState::Gone, _) => words::outbox_gone().to_string(),
            (RowState::Box, _) => words::outbox_box().to_string(),
            (RowState::Waiting, Some(Held::LoginNeeded)) => words::outbox_signed_out().to_string(),
            (RowState::Waiting, Some(Held::Untrusted)) => words::outbox_untrusted().to_string(),
            (RowState::Waiting, Some(Held::Wake)) => match note() {
                Some(note) => words::outbox_wake(&note),
                None => words::outbox_not_woken().to_string(),
            },
            (RowState::Waiting, Some(Held::Retry))
                if self.outbox.failures(&row.id) >= TRIES_BEFORE_THE_CARD =>
            {
                match note() {
                    Some(note) => words::outbox_failing(&note),
                    None => words::outbox_failed().to_string(),
                }
            }
            (RowState::Queued | RowState::Waiting, _) => {
                return match refused.filter(|_| stopped().is_some()) {
                    Some(refused) => Fate::Stuck(Some(refused.clone())),
                    None => Fate::Going,
                }
            }
            _ => return Fate::Going,
        };
        Fate::Stuck(Some(refused.cloned().unwrap_or(said)))
    }

    fn withdraw_gone(&self) {
        let open: Vec<(String, Vec<String>)> = lock(&self.noticed)
            .iter()
            .map(|(id, card)| (id.clone(), card.ids()))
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

    fn offer_send_again(&self, now_ms: i64) {
        let without: Vec<(String, Vec<String>)> = lock(&self.noticed)
            .values()
            .filter(|card| !card.sends)
            .map(|card| (card.session.clone(), card.ids()))
            .collect();
        for (session, ids) in without {
            let Ok(rows) = self.outbox.store().list(Some(&session)) else {
                continue;
            };
            let rows = with_those_ahead(rows, &ids, card::blocks);
            if card::waits_for_a_press(&rows, now_ms) {
                self.raise(session, ids, None, now_ms);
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
            self.raise_again(card, Some(words::refused_acting_off()));
            return;
        }
        match action {
            ActionId::Send => self.send(card),
            ActionId::Discard => self.discard(card),
            _ => {}
        }
    }

    fn raise_again(&self, card: Card, why: Option<&str>) {
        let ids = card.ids();
        self.raise(card.session, ids, why, now_ms());
    }

    fn discard(&self, card: Card) {
        match self.outbox.store().discard_rows(&card.shown) {
            Ok(Some(rows)) => {
                for row in &rows {
                    self.outbox
                        .publish_removed(&row.id, &row.session, "discarded");
                    self.outbox.emit_then(row, OutboxThen::Discarded);
                }
            }
            Ok(None) => self.raise_again(card, Some(words::outbox_changed())),
            Err(_) => self.raise_again(card, None),
        }
    }

    fn send(&self, card: Card) {
        let now = now_ms();
        let stop = self.outbox.stopped_at(&card.session);
        if stop.is_some() && stop != card.stop {
            self.raise_again(card, Some(words::outbox_stopped_since()));
            return;
        }
        let listed = self.outbox.store().list(Some(&card.session));
        let mut rows = with_those_ahead(listed.unwrap_or_default(), &card.ids(), still_queued);
        let outdated = |row: &Row| card.outdated_by(row, stop.is_some(), now);
        if rows.iter().any(outdated) {
            rows.retain(|row| card.shown(&row.id).is_some() || outdated(row));
            let ids = rows.into_iter().map(|row| row.id).collect();
            self.raise(card.session, ids, Some(words::outbox_changed()), now);
            return;
        }
        let ids = match rows.is_empty() {
            true => card.ids(),
            false => rows.iter().map(|row| row.id.clone()).collect(),
        };
        for id in &ids {
            self.outbox.forget_failures(id);
        }
        let sent = Sent::new(card.session.clone(), ids, card.stop.clone());
        for other in lock(&self.sent).iter_mut() {
            other.ids.retain(|id| !sent.ids.contains(id));
        }
        card::by_press(&mut rows, now);
        let mut refused = HashMap::new();
        let mut woken = false;
        for row in rows {
            if never_moves(&row, now) {
                break;
            }
            let Some(shown) = card.shown(&row.id) else {
                continue;
            };
            let tried = self.send_row((&row.id, shown), card.stop.as_ref(), &mut woken);
            let Err(e) = tried else {
                continue;
            };
            if passing_refusal(&e.message) {
                continue;
            }
            refused.insert(row.id, sentence(&e.message));
            if sent.stop.is_some() {
                break;
            }
        }
        lock(&self.sent).push(sent);
        self.look_at_sent(now_ms(), Some(&refused));
    }

    fn send_row(
        &self,
        (id, shown): (&str, &str),
        stop: Option<&StopId>,
        woken: &mut bool,
    ) -> Result<(), ApiError> {
        let Ok(Some(row)) = self.outbox.store().get(id) else {
            return Ok(());
        };
        let standing = row.standing(now_ms());
        let moves = matches!(standing, Standing::NotSent | Standing::Waiting);
        if !moves || row.digest() != shown {
            return Ok(());
        }
        let press = |woken: bool| match woken {
            true => Press::Woken(stop.cloned()),
            false => Press::Card(stop.cloned()),
        };
        if stop.is_some() && row.state != RowState::Stopped {
            *woken |= self.outbox.wake_row(id, press(*woken))?;
        }
        let retries = row.state == RowState::Waiting && row.why == Some(Held::Retry);
        if standing == Standing::NotSent || retries {
            self.outbox.resend_row(id, shown, press(*woken))?;
            *woken |= row.state == RowState::Stopped;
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
