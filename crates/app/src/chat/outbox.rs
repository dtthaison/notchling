use std::collections::{BTreeMap, HashMap, VecDeque};

use notchling_engine::contract::{channel, Tool as ContractTool};
use notchling_engine::outbox::{
    holds_command, standing, Kind, Standing, State, Tool, Via, Why, UNFOLLOWED,
};
use notchling_engine::sessions::Agent;
use notchling_engine::terminal::input_box;
use notchling_engine::transcript::model::Conversation;
use notchling_engine::transcript::stored::{is_blank, same_words, squeezed as squeeze};
use notchling_local_api::{topics, Event};
use serde_json::Value;

use super::busy::Busy;
use super::outgoing::{sent_since, Outgoing, Turns, Wanted, GRACE_MS};
use crate::acting::Request;

const SENT_KEPT: usize = 50;
const GONE_KEPT: usize = 200;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OutboxRow {
    pub id: String,
    pub session: String,
    pub tool: Tool,
    pub kind: Kind,
    pub text: String,
    pub state: State,
    pub why: Option<Why>,
    pub boxed: Option<String>,
    pub error: Option<String>,
    pub folder: Option<String>,
    pub position: usize,
    pub queued_ms: i64,
    pub updated_ms: i64,
    pub attempt_ms: Option<i64>,
    pub aside_at_ms: Option<i64>,
    pub aside_ms: Option<i64>,
    pub held_until_ms: Option<i64>,
    pub joined: u32,
    pub via: Via,
    pub take_back: bool,
}

fn word<'a>(value: &'a Value, key: &str) -> Option<&'a str> {
    value.get(key).and_then(Value::as_str)
}

impl OutboxRow {
    pub fn is_starting(&self) -> bool {
        self.state == State::Sending
            && ContractTool::parse(self.tool.as_str()).is_some_and(channel::answers_once_started)
    }

    pub fn standing(&self) -> Standing {
        standing(self.state, self.why, self.held_until_ms.is_some())
    }

    pub fn is_taken_back(&self) -> bool {
        self.state == State::Unsure && self.why == Some(Why::TakenBack)
    }

    pub fn from_wire(value: &Value) -> Option<OutboxRow> {
        Some(OutboxRow {
            id: word(value, "id")?.to_owned(),
            session: word(value, "session")?.to_owned(),
            tool: Tool::parse(word(value, "tool")?)?,
            kind: Kind::parse(word(value, "kind")?)?,
            text: word(value, "text")?.to_owned(),
            state: State::parse(word(value, "state")?)?,
            why: word(value, "why").and_then(Why::parse),
            boxed: word(value, "box").map(str::to_owned),
            take_back: value.get("takeBack").and_then(Value::as_bool) == Some(true),
            error: word(value, "error").map(str::to_owned),
            folder: word(value, "folder").map(str::to_owned),
            position: value
                .get("position")
                .and_then(Value::as_u64)
                .map_or(1, |n| n as usize),
            queued_ms: value.get("queuedMs").and_then(Value::as_i64).unwrap_or(0),
            updated_ms: value.get("updatedMs").and_then(Value::as_i64).unwrap_or(0),
            attempt_ms: value.get("attemptMs").and_then(Value::as_i64),
            aside_at_ms: value.get("asideAtMs").and_then(Value::as_i64),
            aside_ms: value.get("asideMs").and_then(Value::as_i64),
            held_until_ms: value.get("heldUntilMs").and_then(Value::as_i64),
            joined: value
                .get("joined")
                .and_then(Value::as_u64)
                .map_or(1, |n| u32::try_from(n).unwrap_or(1)),
            via: Via::parse(word(value, "via").unwrap_or("chat")).unwrap_or(Via::Chat),
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Wait {
    Waiting,
    Dropped,
    Left,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Status {
    Queued,
    QueuedRetry,
    CantWake(Option<String>),
    Waking,
    NeedsTrust(String),
    Checking,
    Unreadable,
    LoginNeeded,
    WaitingDialog,
    StartupQuestion(String),
    NeedsAnswer,
    Busy(Busy),
    WaitsForTurn,
    WaitsForQueue(Tool),
    WaitsForPrevious,
    Editing,
    Sending,
    QueuedInSession(Tool),
    QueuedWhileCompacting(Tool),
    Sent,
    MayBeIn,
    MayBeInHolding(i64),
    NotSent,
    NeverRead(Option<i64>),
    AnswerUnseen,
    BoxHasText(String),
    BoxHoldsThis,
    Stopped,
    NotFound,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Button {
    Edit,
    Remove,
    Retry,
    MarkAsSent,
    ClearBoxAndSend,
    ResumeAndSend,
    TrustFolder,
    ShowTerminal,
    CopyAttach,
    Dismiss,
    Steer,
    TakeBack,
    StopCommand,
}

impl Button {
    pub fn request(self, id: &str, session: &str, shown: &str) -> Option<Request> {
        match self {
            Button::Edit
            | Button::ShowTerminal
            | Button::CopyAttach
            | Button::Dismiss
            | Button::TrustFolder
            | Button::Steer
            | Button::StopCommand => None,
            Button::Remove | Button::TakeBack => Some(Request::outbox_remove(id, session, shown)),
            Button::MarkAsSent => Some(Request::outbox_mark_sent(id, session)),
            Button::Retry => Some(Request::outbox_resend(id, session, false, false)),
            Button::ClearBoxAndSend => Some(Request::outbox_resend(id, session, true, false)),
            Button::ResumeAndSend => Some(Request::outbox_resend(id, session, false, true)),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Bubble {
    pub id: String,
    pub text: String,
    pub status: Status,
    pub buttons: Vec<Button>,
    pub joined: u32,
}

fn collapsed(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

pub fn bubble(row: &OutboxRow) -> Bubble {
    let (status, buttons) = match row.state {
        State::Queued | State::Waiting if row.standing() == Standing::Held => {
            (Status::Editing, Vec::new())
        }
        State::Queued => (Status::Queued, vec![Button::Edit, Button::Remove]),
        State::Waiting if row.why == Some(Why::Answer) => {
            (Status::NeedsAnswer, vec![Button::Remove])
        }
        State::Waiting if row.why == Some(Why::Unreadable) => (
            Status::Unreadable,
            vec![Button::ShowTerminal, Button::Edit, Button::Remove],
        ),
        State::Waiting if row.why == Some(Why::LoginNeeded) => (
            Status::LoginNeeded,
            vec![Button::ShowTerminal, Button::Edit, Button::Remove],
        ),
        State::Waiting if row.why == Some(Why::Untrusted) && row.folder.is_some() => (
            Status::NeedsTrust(row.folder.clone().unwrap_or_default()),
            vec![Button::TrustFolder, Button::Edit, Button::Remove],
        ),
        State::Waiting if row.why == Some(Why::Wake) => (
            Status::CantWake(row.error.clone()),
            vec![Button::Retry, Button::Edit, Button::Remove],
        ),
        State::Waiting if row.why == Some(Why::Untrusted) => (
            Status::CantWake(row.error.clone()),
            vec![Button::Edit, Button::Remove],
        ),
        State::Waiting => {
            let status = match row.why {
                Some(Why::Retry) => Status::QueuedRetry,
                Some(Why::Checking) => Status::Checking,
                Some(Why::Waking) => Status::Waking,
                Some(Why::Dialog) => Status::WaitingDialog,
                Some(Why::Turn) => Status::WaitsForTurn,
                Some(Why::Queue) => Status::WaitsForQueue(row.tool),
                _ => Status::Queued,
            };
            (status, vec![Button::Edit, Button::Remove])
        }
        State::Sending => {
            let status = match row.why {
                _ if row.is_starting() => Status::Sent,
                Some(Why::Waking) => Status::Waking,
                _ => Status::Sending,
            };
            let take_back = row.take_back.then_some(Button::TakeBack);
            (status, take_back.into_iter().collect())
        }
        State::InQueue if row.tool == Tool::Notchling => (
            Status::QueuedInSession(row.tool),
            vec![Button::Steer, Button::TakeBack],
        ),
        State::InQueue => (Status::QueuedInSession(row.tool), Vec::new()),
        State::Unsure if row.standing() == Standing::NotSent => {
            let holds = row.aside_at_ms.filter(|_| row.aside_ms.is_none());
            let status = match row.is_taken_back() {
                true => Status::NotSent,
                false => Status::NeverRead(holds),
            };
            (status, vec![Button::Retry, Button::Remove])
        }
        State::Unsure => {
            let status = match (row.aside_ms, row.aside_at_ms) {
                _ if row.why == Some(Why::Answer) => Status::AnswerUnseen,
                (None, Some(at)) => Status::MayBeInHolding(at),
                _ => Status::MayBeIn,
            };
            (status, vec![Button::Retry, Button::MarkAsSent])
        }
        State::Box => {
            let boxed = row.boxed.as_deref().unwrap_or_default();
            let shown = collapsed(boxed);
            let same = same_words(boxed, &row.text)
                || input_box::holds_message(boxed, &row.text)
                || holds_command(row.tool, boxed, &row.text);
            let status = if !is_blank(boxed) && same {
                Status::BoxHoldsThis
            } else {
                Status::BoxHasText(shown)
            };
            (
                status,
                vec![Button::ClearBoxAndSend, Button::Edit, Button::Remove],
            )
        }
        State::Stopped => (
            Status::Stopped,
            vec![Button::ResumeAndSend, Button::Edit, Button::Remove],
        ),
        State::Gone => (Status::NotFound, vec![Button::Remove]),
    };
    Bubble {
        id: row.id.clone(),
        text: row.text.clone(),
        status,
        buttons,
        joined: row.joined,
    }
}

fn blocks_next(row: &OutboxRow) -> bool {
    match row.state {
        State::Unsure => row.aside_ms.is_none(),
        State::Box | State::Stopped | State::Gone | State::InQueue => true,
        State::Waiting if row.why == Some(Why::Answer) => true,
        State::Queued | State::Waiting => row.held_until_ms.is_some(),
        State::Sending => false,
    }
}

pub fn offer_terminal(bubbles: &mut [Bubble]) {
    for bubble in bubbles {
        let asks = matches!(
            bubble.status,
            Status::WaitingDialog | Status::NeedsAnswer | Status::AnswerUnseen
        );
        if asks && !bubble.buttons.contains(&Button::ShowTerminal) {
            bubble
                .buttons
                .splice(0..0, [Button::ShowTerminal, Button::Dismiss]);
        }
    }
}

pub fn explain_blocker(bubbles: &mut [Bubble], agent: &Agent) {
    let Some(blocker) = agent.blocker.as_ref().filter(|_| agent.node.is_none()) else {
        return;
    };
    for bubble in bubbles {
        let held = matches!(
            bubble.status,
            Status::Queued
                | Status::QueuedRetry
                | Status::Checking
                | Status::WaitingDialog
                | Status::WaitsForTurn
        );
        if held {
            bubble.status = Status::StartupQuestion(blocker.text.clone());
            bubble
                .buttons
                .splice(0..0, [Button::CopyAttach, Button::ShowTerminal]);
        }
    }
}

pub fn head_needs_you(rows: &[OutboxRow]) -> bool {
    rows.first().is_some_and(|head| {
        matches!(
            head.state,
            State::Unsure | State::Box | State::Stopped | State::Gone
        )
    })
}

fn shown_by_transcript(row: &OutboxRow, turns: &mut Turns) -> bool {
    let since = match row.state {
        State::Sending => row.updated_ms,
        State::Unsure if !row.is_taken_back() => row.attempt_ms.unwrap_or(row.queued_ms),
        _ => return false,
    };
    turns.take(&Wanted::of(&row.text), since as f64)
}

pub fn waiting_in<'a>(agent: Option<&Agent>, queued: &'a [String]) -> &'a [String] {
    match agent.is_some_and(Agent::rests) {
        true => &[],
        false => queued,
    }
}

pub fn hidden_queued(queued: &[String], rows: &[OutboxRow]) -> Option<usize> {
    let held = rows.iter().find(|r| r.state == State::InQueue)?;
    let pictured = input_box::Pictured::of(&held.text);
    let wanted = Wanted::of(&held.text);
    queued.iter().position(|entry| {
        same_words(entry, &held.text)
            || wanted.is_queued(entry)
            || pictured
                .as_ref()
                .is_some_and(|pictured| pictured.is_shown_as(entry, None))
    })
}

fn take_entry(queued: &[String], taken: &mut Vec<usize>, text: &str) -> bool {
    let wanted = Wanted::of(text);
    let found = queued
        .iter()
        .enumerate()
        .position(|(at, entry)| !taken.contains(&at) && wanted.is_queued(entry));
    if let Some(at) = found {
        taken.push(at);
    }
    found.is_some()
}

pub fn hidden_by_bubbles(queued: &[String], bubbles: &[Bubble]) -> Vec<usize> {
    let mut taken = Vec::new();
    for status_is_sent in [false, true] {
        for bubble in bubbles {
            let wanted = match bubble.status {
                Status::QueuedInSession(_)
                | Status::QueuedWhileCompacting(_)
                | Status::NeverRead(_) => !status_is_sent,
                Status::Sent => status_is_sent,
                _ => false,
            };
            if wanted {
                take_entry(queued, &mut taken, &bubble.text);
            }
        }
    }
    taken.sort_unstable();
    taken
}

pub fn unbubbled_entries(
    outgoing: Vec<(String, Option<String>)>,
    bubbles: &[Bubble],
) -> Vec<(String, Option<String>)> {
    let mut covered: Vec<String> = bubbles.iter().map(|b| squeeze(&b.text)).collect();
    let mut by_id = vec![false; outgoing.len()];
    for (at, (_, id)) in outgoing.iter().enumerate() {
        let Some(bubble) = id
            .as_deref()
            .and_then(|id| bubbles.iter().find(|b| b.id == id))
        else {
            continue;
        };
        by_id[at] = true;
        let own = squeeze(&bubble.text);
        if let Some(at) = covered.iter().position(|c| *c == own) {
            covered.remove(at);
        }
    }
    outgoing
        .into_iter()
        .zip(by_id)
        .filter(|((text, _), taken)| {
            if *taken {
                return false;
            }
            let key = squeeze(text);
            match covered.iter().position(|c| *c == key) {
                Some(at) => {
                    covered.remove(at);
                    false
                }
                None => true,
            }
        })
        .map(|(entry, _)| entry)
        .collect()
}

pub fn unbubbled(outgoing: Vec<String>, bubbles: &[Bubble]) -> Vec<String> {
    unbubbled_entries(outgoing.into_iter().map(|t| (t, None)).collect(), bubbles)
        .into_iter()
        .map(|(text, _)| text)
        .collect()
}

pub fn deliver(list: &mut [Outgoing], text: &str, now_ms: i64, row: Option<&str>) {
    if let Some(out) = list
        .iter_mut()
        .find(|o| o.text == text && o.delivered_at.is_none())
    {
        out.delivered(now_ms);
        out.boxed = row.map(str::to_owned);
    }
}

pub fn drop_boxed(list: &mut Vec<Outgoing>, shows: impl Fn(&str) -> bool) {
    list.retain(|o| !o.boxed.as_deref().is_some_and(&shows));
}

pub fn drop_covered(lists: &mut HashMap<String, Vec<Outgoing>>, covers: impl Fn(&str) -> bool) {
    for list in lists.values_mut() {
        drop_boxed(list, &covers);
    }
}

pub fn forget(list: &mut Vec<Outgoing>, row: &str) {
    list.retain(|o| o.boxed.as_deref() != Some(row));
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct SentRow {
    row: OutboxRow,
    at_ms: i64,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct OutboxFeed {
    rows: BTreeMap<String, Vec<OutboxRow>>,
    sent: BTreeMap<String, Vec<SentRow>>,
    gone: VecDeque<(String, String)>,
    known: bool,
}

fn queue_order(row: &OutboxRow) -> (i64, usize) {
    (row.queued_ms, row.position)
}

fn place(list: &mut Vec<OutboxRow>, row: OutboxRow) {
    let key = queue_order(&row);
    let at = list
        .iter()
        .position(|known| queue_order(known) > key)
        .unwrap_or(list.len());
    list.insert(at, row);
}

impl OutboxFeed {
    pub fn seed(&mut self, list: &[Value]) {
        self.known = true;
        self.rows.clear();
        for row in list.iter().filter_map(OutboxRow::from_wire) {
            self.listed_again(&row.id);
            place(self.rows.entry(row.session.clone()).or_default(), row);
        }
        self.prune_sent();
    }

    pub fn clear_rows(&mut self) {
        self.known = false;
        self.rows.clear();
    }

    pub fn reseed_rows(&mut self, fresh: OutboxFeed) {
        self.known = fresh.known;
        self.rows = fresh.rows;
        self.gone.extend(fresh.gone);
        let listed: Vec<String> = self.rows.values().flatten().map(|r| r.id.clone()).collect();
        for id in listed {
            self.listed_again(&id);
        }
        for (session, list) in fresh.sent {
            self.sent.entry(session).or_default().extend(list);
        }
        self.prune_sent();
    }

    pub fn known(&self) -> bool {
        self.known
    }

    pub fn shows(&self, id: &str) -> bool {
        self.rows.values().flatten().any(|row| row.id == id)
            || self.sent.values().flatten().any(|kept| kept.row.id == id)
    }

    pub fn covers(&self, id: &str) -> bool {
        self.shows(id) || self.dropped(id)
    }

    pub fn wait(&self, id: &str, text: &str) -> Wait {
        match self.rows.values().flatten().find(|row| row.id == id) {
            Some(row) if row.state == State::Gone || row.text != text => Wait::Dropped,
            Some(_) => Wait::Waiting,
            None if self.dropped(id) => Wait::Dropped,
            None => Wait::Left,
        }
    }

    pub fn removed(&self, id: &str) -> Option<&str> {
        let found = self.gone.iter().find(|(gone, _)| gone == id);
        found.map(|(_, why)| why.as_str())
    }

    fn dropped(&self, id: &str) -> bool {
        self.removed(id).is_some_and(|why| why != "sent")
    }

    fn remember_gone(&mut self, id: &str, why: &str) -> bool {
        if self.removed(id).is_some() {
            return false;
        }
        self.gone.push_back((id.to_owned(), why.to_owned()));
        if self.gone.len() > GONE_KEPT {
            self.gone.pop_front();
        }
        true
    }

    fn listed_again(&mut self, id: &str) {
        self.gone.retain(|(gone, _)| gone != id);
    }

    fn prune_sent(&mut self) -> bool {
        let rows = &self.rows;
        let before: usize = self.sent.values().map(Vec::len).sum();
        for list in self.sent.values_mut() {
            list.retain(|kept| !rows.values().flatten().any(|row| row.id == kept.row.id));
        }
        self.sent.retain(|_, list| !list.is_empty());
        before != self.sent.values().map(Vec::len).sum::<usize>()
    }

    pub fn rows(&self, session: &str) -> &[OutboxRow] {
        self.rows.get(session).map_or(&[], Vec::as_slice)
    }

    pub fn rows_for(&self, agent: &Agent) -> &[OutboxRow] {
        self.rows(&agent.outbox_key())
    }

    pub fn holding_until(&self, agent: &Agent) -> Option<i64> {
        self.rows_for(agent)
            .iter()
            .find(|row| row.state == State::Unsure && row.aside_ms.is_none())
            .and_then(|row| row.aside_at_ms)
    }

    pub fn needs_you(&self, agent: &Agent) -> bool {
        head_needs_you(self.rows_for(agent))
    }

    pub fn bubbles_for(&self, agent: &Agent) -> Vec<Bubble> {
        self.bubbles(&agent.outbox_key())
    }

    pub fn settle_for(&mut self, agent: &Agent, conversation: &Conversation, now_ms: i64) -> bool {
        self.settle(&agent.outbox_key(), conversation, now_ms)
    }

    pub fn apply(&mut self, event: &Event, now_ms: i64) -> bool {
        match event.event.as_str() {
            topics::OUTBOX_CHANGED => event
                .data
                .get("row")
                .and_then(OutboxRow::from_wire)
                .is_some_and(|row| self.upsert(row)),
            topics::OUTBOX_REMOVED => {
                let Some(id) = word(&event.data, "id") else {
                    return false;
                };
                match word(&event.data, "why").unwrap_or("removed") {
                    "sent" => {
                        self.remember_gone(id, "sent");
                        self.sent(id, now_ms)
                    }
                    UNFOLLOWED => self.take(id).is_some(),
                    why => {
                        let taken = self.take(id).is_some();
                        self.remember_gone(id, why) || taken
                    }
                }
            }
            _ => false,
        }
    }

    fn upsert(&mut self, row: OutboxRow) -> bool {
        self.listed_again(&row.id);
        let list = self.rows.entry(row.session.clone()).or_default();
        let changed = match list.iter_mut().find(|r| r.id == row.id) {
            Some(known) if *known == row => false,
            Some(known) => {
                *known = row;
                true
            }
            None => {
                place(list, row);
                true
            }
        };
        self.prune_sent() || changed
    }

    fn take(&mut self, id: &str) -> Option<OutboxRow> {
        let mut found = None;
        for list in self.rows.values_mut() {
            if let Some(at) = list.iter().position(|r| r.id == id) {
                found = Some(list.remove(at));
                break;
            }
        }
        self.rows.retain(|_, list| !list.is_empty());
        found
    }

    pub fn sent(&mut self, id: &str, now_ms: i64) -> bool {
        let Some(row) = self.take(id) else {
            return false;
        };
        let list = self.sent.entry(row.session.clone()).or_default();
        list.push(SentRow { row, at_ms: now_ms });
        if list.len() > SENT_KEPT {
            list.remove(0);
        }
        true
    }

    pub fn settle(&mut self, session: &str, conversation: &Conversation, now_ms: i64) -> bool {
        let Some(list) = self.sent.get_mut(session) else {
            return false;
        };
        let before = list.len();
        let mut turns = Turns::new(conversation);
        list.retain(|kept| {
            let arrived = turns.take(&Wanted::of(&kept.row.text), sent_since(kept.row.queued_ms));
            !arrived && now_ms.saturating_sub(kept.at_ms) < GRACE_MS
        });
        let changed = list.len() != before;
        if list.is_empty() {
            self.sent.remove(session);
        }
        changed
    }

    pub fn sent_expired(&self, agent: &Agent, now_ms: i64) -> bool {
        self.sent
            .get(&agent.outbox_key())
            .into_iter()
            .flatten()
            .any(|kept| now_ms.saturating_sub(kept.at_ms) >= GRACE_MS)
    }

    pub fn bubbles(&self, session: &str) -> Vec<Bubble> {
        self.bubbles_in(session, &Conversation::default())
    }

    pub fn bubbles_for_in(&self, agent: &Agent, conversation: &Conversation) -> Vec<Bubble> {
        let mut bubbles = self.bubbles_in(&agent.outbox_key(), conversation);
        explain_blocker(&mut bubbles, agent);
        bubbles
    }

    pub fn bubbles_for_in_at(
        &self,
        agent: &Agent,
        conversation: &Conversation,
        now_ms: i64,
    ) -> Vec<Bubble> {
        let mut bubbles = self.bubbles_with(&agent.outbox_key(), conversation, Some(now_ms));
        explain_blocker(&mut bubbles, agent);
        bubbles
    }

    pub fn bubbles_in(&self, session: &str, conversation: &Conversation) -> Vec<Bubble> {
        self.bubbles_with(session, conversation, None)
    }

    fn bubbles_with(
        &self,
        session: &str,
        conversation: &Conversation,
        now_ms: Option<i64>,
    ) -> Vec<Bubble> {
        let mut turns = Turns::new(conversation);
        let mut out: Vec<Bubble> = Vec::new();
        for kept in self.sent.get(session).into_iter().flatten() {
            if now_ms.is_some_and(|now| now.saturating_sub(kept.at_ms) >= GRACE_MS) {
                continue;
            }
            turns.take(&Wanted::of(&kept.row.text), sent_since(kept.row.queued_ms));
            out.push(Bubble {
                id: kept.row.id.clone(),
                text: kept.row.text.clone(),
                status: Status::Sent,
                buttons: Vec::new(),
                joined: kept.row.joined,
            });
        }
        let mut shown: Vec<(&OutboxRow, Bubble)> = Vec::new();
        for row in self.rows(session) {
            if !shown_by_transcript(row, &mut turns) {
                shown.push((row, bubble(row)));
            }
        }
        let mut taken: Vec<usize> = Vec::new();
        for state in [State::InQueue, State::Sending] {
            for (row, bubble) in shown.iter_mut().filter(|(row, _)| row.state == state) {
                if take_entry(&conversation.queued, &mut taken, &row.text) {
                    bubble.status = Status::QueuedInSession(row.tool);
                }
            }
        }
        let mut blocked = false;
        for (row, mut bubble) in shown {
            if blocked && bubble.status == Status::Queued {
                bubble.status = Status::WaitsForPrevious;
            }
            blocked |= blocks_next(row);
            out.push(bubble);
        }
        out
    }

    pub fn is_empty(&self) -> bool {
        self.rows.is_empty() && self.sent.is_empty()
    }
}

#[cfg(test)]
#[path = "outbox_tests.rs"]
mod tests;
