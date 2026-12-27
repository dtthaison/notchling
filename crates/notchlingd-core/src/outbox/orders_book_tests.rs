use notchling_engine::outbox::{OutboxStore, Row, State};
use std::collections::HashSet;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub(super) enum Rule {
    Once,
    NotLost,
    TakenBack,
    Stopped,
    Order,
    NotStuck,
    Behind,
    OneProcess,
    NoSpin,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Fault {
    pub(super) rule: Rule,
    pub(super) what: String,
}

#[derive(Debug, Clone)]
struct Told {
    words: String,
    session: usize,
    place: i64,
    reached: usize,
    retries: usize,
    away: bool,
    may_be_in: bool,
    inside: usize,
    settled: bool,
    changed: bool,
}

#[derive(Default)]
pub(super) struct Book {
    told: Vec<Told>,
    fault: Option<Fault>,
    spells: HashSet<(String, Option<i64>)>,
    streaks: [Vec<usize>; 2],
    steps: usize,
}

pub(super) fn words_in(text: &str) -> Vec<String> {
    text.split("\n\n").map(String::from).collect()
}

fn needs_the_user(state: State) -> bool {
    matches!(
        state,
        State::Unsure | State::Box | State::Stopped | State::Gone
    )
}

impl Book {
    pub(super) fn fault(&mut self, rule: Rule, what: String) {
        self.fault.get_or_insert(Fault { rule, what });
    }

    pub(super) fn found(&self) -> Option<Fault> {
        self.fault.clone()
    }

    pub(super) fn next_words(&self) -> String {
        format!("message {:03}", self.told.len())
    }

    pub(super) fn sent(&mut self, session: usize, row: &Row, words: &str, changed: bool) {
        self.told.push(Told {
            words: words.to_string(),
            session,
            place: row.n,
            reached: 0,
            retries: 0,
            away: false,
            may_be_in: false,
            inside: 0,
            settled: false,
            changed,
        });
    }

    fn each(&mut self, words: &[String], then: impl Fn(&mut Told)) {
        for told in &mut self.told {
            if words.contains(&told.words) {
                then(told);
            }
        }
    }

    pub(super) fn hidden(&mut self, words: &[String], inside: &[String]) {
        self.each(words, |told| {
            told.may_be_in = true;
            told.inside = inside.iter().filter(|text| **text == told.words).count();
        });
    }

    pub(super) fn taken_away(&mut self, words: &[String], state: State, inside: &[String]) {
        let may_be_in = matches!(state, State::Unsure | State::InQueue);
        let read = |told: &&Told| told.reached > 0 && words.contains(&told.words);
        let read = self.told.iter().find(read).map(|told| told.words.clone());
        if let Some(words) = read.filter(|_| !may_be_in) {
            let what = format!("{words:?} was taken away after the session read it");
            self.fault(Rule::TakenBack, what);
        }
        match may_be_in {
            true => self.hidden(words, inside),
            false => self.each(words, |told| told.away = true),
        }
    }

    pub(super) fn sent_again(&mut self, words: &[String], state: State) {
        self.each(words, |told| {
            told.retries += usize::from(state == State::Unsure);
            told.changed = true;
        });
    }

    pub(super) fn reached(&mut self, session: usize, text: &str) {
        for words in words_in(text) {
            let Some(at) = self.told.iter().position(|told| told.words == words) else {
                continue;
            };
            self.told[at].reached += 1;
            let told = self.told[at].clone();
            let later = self.told.iter().find(|other| {
                other.session == session
                    && other.reached > 0
                    && other.place > told.place
                    && !other.changed
            });
            let later = later.map(|other| other.words.clone());
            if told.session != session {
                self.fault(Rule::Once, format!("{words:?} went to another session"));
            }
            if told.away {
                let what = format!("{words:?} was taken away and reached the session");
                self.fault(Rule::TakenBack, what);
            }
            if told.may_be_in {
                self.told[at].inside = told.inside.saturating_sub(1);
            }
            if told.may_be_in && told.inside == 0 {
                let what = format!("{words:?} was sent after it was removed as unsure");
                self.fault(Rule::TakenBack, what);
            }
            if told.reached > 1 + told.retries {
                let what = format!("{words:?} reached the session {} times", told.reached);
                self.fault(Rule::Once, what);
            }
            if let Some(later) = later.filter(|_| !told.changed) {
                let what = format!("{words:?} reached the session after {later:?}");
                self.fault(Rule::Order, what);
            }
        }
    }

    pub(super) fn notes_the_unsure(&mut self, store: &OutboxStore, jobs: &[&str]) {
        for row in store.list(None).unwrap() {
            let n = jobs.iter().position(|job| *job == row.session).unwrap();
            if row.state == State::Unsure && self.spells.insert((row.id, row.attempt_ms)) {
                self.streaks[n].push(self.steps);
            }
        }
    }

    fn notes_the_sent(&mut self, shown: &HashSet<String>) {
        for told in &mut self.told {
            let by_user = told.away || told.may_be_in;
            if told.settled || by_user || told.reached == 0 || shown.contains(&told.words) {
                continue;
            }
            told.settled = true;
            self.streaks[told.session].retain(|at| *at == self.steps);
        }
        self.steps += 1;
    }

    pub(super) fn is_checked(&mut self, store: &OutboxStore, jobs: &[&str]) {
        self.notes_the_unsure(store, jobs);
        let rows = store.list(None).unwrap();
        let shown: HashSet<String> = rows.iter().flat_map(|row| words_in(&row.text)).collect();
        self.notes_the_sent(&shown);
        let lost = self.told.iter().find(|told| {
            let settled = told.away || told.may_be_in || told.reached > 0;
            !settled && !shown.contains(&told.words)
        });
        if let Some(words) = lost.map(|told| told.words.clone()) {
            let what = format!("{words:?} is in no list and never reached the session");
            self.fault(Rule::NotLost, what);
        }
    }

    pub(super) fn is_settled(&mut self, store: &OutboxStore, jobs: &[&str]) {
        self.notes_the_unsure(store, jobs);
        for (n, job) in jobs.iter().enumerate() {
            let rows = store.list(Some(job)).unwrap();
            let waits = |row: &&Row| matches!(row.state, State::Queued | State::Waiting);
            let behind = rows.iter().find(waits).map(|row| row.text.clone());
            let in_queue = rows.into_iter().find(|row| row.state == State::InQueue);
            let head = store.head(job).unwrap();
            let unsure = head.as_ref().filter(|row| row.state == State::Unsure);
            if let (Some(row), Some(behind), true) = (unsure, behind, self.streaks[n].len() < 2) {
                let what = format!("{behind:?} waits behind {:?} for good", row.text);
                self.fault(Rule::Behind, what);
            }
            let stuck = in_queue.or(head.filter(|row| !needs_the_user(row.state)));
            if let Some(row) = stuck {
                let what = format!("{:?} still is {:?} {:?}", row.text, row.state, row.why);
                self.fault(Rule::NotStuck, what);
            }
        }
    }
}
