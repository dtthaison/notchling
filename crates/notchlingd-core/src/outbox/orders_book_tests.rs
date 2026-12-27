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
    changed: bool,
}

#[derive(Default)]
pub(super) struct Book {
    told: Vec<Told>,
    fault: Option<Fault>,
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

    pub(super) fn hidden(&mut self, words: &[String]) {
        self.each(words, |told| told.may_be_in = true);
    }

    pub(super) fn taken_away(&mut self, words: &[String], state: State) {
        let may_be_in = matches!(state, State::Unsure | State::InQueue);
        let read = |told: &&Told| told.reached > 0 && words.contains(&told.words);
        let read = self.told.iter().find(read).map(|told| told.words.clone());
        if let Some(words) = read.filter(|_| !may_be_in) {
            let what = format!("{words:?} was taken away after the session read it");
            self.fault(Rule::TakenBack, what);
        }
        self.each(words, |told| match may_be_in {
            true => told.may_be_in = true,
            false => told.away = true,
        });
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

    pub(super) fn is_checked(&mut self, store: &OutboxStore) {
        let rows = store.list(None).unwrap();
        let shown: HashSet<String> = rows.iter().flat_map(|row| words_in(&row.text)).collect();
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
        for job in jobs {
            let rows = store.list(Some(job)).unwrap();
            let in_queue = rows.into_iter().find(|row| row.state == State::InQueue);
            let head = store.head(job).unwrap();
            let stuck = in_queue.or(head.filter(|row| !needs_the_user(row.state)));
            if let Some(row) = stuck {
                let what = format!("{:?} still is {:?} {:?}", row.text, row.state, row.why);
                self.fault(Rule::NotStuck, what);
            }
        }
    }
}
