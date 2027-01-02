use notchling_engine::outbox::{Row, Standing, State, Why};
use notchling_engine::sessions::fresh::StopId;
use notchling_locale::inbox as words;

pub(super) struct Card {
    pub session: String,
    pub shown: Vec<(String, String)>,
    pub stop: Option<StopId>,
    pub sends: bool,
}

impl Card {
    pub fn ids(&self) -> Vec<String> {
        self.shown.iter().map(|(id, _)| id.clone()).collect()
    }

    pub fn shown(&self, id: &str) -> Option<&str> {
        let found = self.shown.iter().find(|(shown, _)| shown == id);
        found.map(|(_, digest)| digest.as_str())
    }

    pub fn outdated_by(&self, row: &Row, stopped: bool, now_ms: i64) -> bool {
        match (self.shown(&row.id), row.standing(now_ms)) {
            (Some(shown), _) => shown != row.digest(),
            (None, Standing::NotSent) => true,
            (None, Standing::Waiting) => stopped,
            (None, _) => false,
        }
    }
}

pub(super) struct Tally {
    messages: u32,
    unsure: u32,
    behind: u32,
    together: bool,
    pub sends: bool,
}

impl Tally {
    pub fn of(rows: &[Row], now_ms: i64) -> Tally {
        let stuck = |row: &Row| never_moves(row, now_ms);
        let may_be_in = |row: &Row| row.standing(now_ms) == Standing::MayBeIn;
        let behind = rows.iter().skip_while(|row| !stuck(row)).skip(1);
        let mut ahead = rows.iter().take_while(|row| !stuck(row));
        Tally {
            messages: messages(rows.iter()),
            unsure: messages(rows.iter().filter(|row| may_be_in(row))),
            behind: messages(behind.filter(|row| !may_be_in(row))),
            together: rows.iter().any(|row| row.messages() > 1),
            sends: ahead.any(|row| can_go(row, now_ms)),
        }
    }

    pub fn says(&self, name: &str, why: Option<&str>) -> String {
        let waited = match self.together {
            true => words::outbox_not_out(self.messages, name),
            false => words::outbox_waited(self.messages, name),
        };
        let unsure = (self.unsure > 0).then(|| words::outbox_unsure(self.unsure));
        let behind = (self.behind > 0).then(|| words::outbox_behind(self.behind));
        let said = [why.map(str::to_string), unsure, behind, Some(waited)];
        said.into_iter().flatten().collect::<Vec<_>>().join(" ")
    }
}

fn messages<'a>(rows: impl Iterator<Item = &'a Row>) -> u32 {
    rows.map(Row::messages).sum()
}

fn can_go(row: &Row, now_ms: i64) -> bool {
    match row.standing(now_ms) {
        Standing::NotSent | Standing::Waiting | Standing::Sending | Standing::Held => true,
        Standing::NoSession | Standing::MayBeIn | Standing::InQueue => false,
    }
}

pub(super) fn waits_for_a_press(rows: &[Row], now_ms: i64) -> bool {
    rows.iter()
        .take_while(|row| !never_moves(row, now_ms))
        .any(|row| row.standing(now_ms) == Standing::NotSent)
}

pub(super) fn reason(rows: &[Row], now_ms: i64) -> Option<&'static str> {
    rows.iter()
        .find_map(|row| match (row.standing(now_ms), row.state) {
            (Standing::NoSession, _) => Some(words::outbox_gone()),
            (Standing::NotSent, State::Unsure) => Some(words::outbox_not_read()),
            _ => None,
        })
}

pub(super) fn never_moves(row: &Row, now_ms: i64) -> bool {
    match row.standing(now_ms) {
        Standing::NoSession => true,
        Standing::MayBeIn => stays_in_front(row),
        _ => false,
    }
}

pub(super) fn stays_in_front(row: &Row) -> bool {
    row.state == State::Unsure && row.aside_ms.is_none() && row.aside_at_ms.is_none()
}

pub(super) fn takes_its_turn(row: &Row) -> bool {
    match row.state {
        State::InQueue => true,
        State::Waiting => matches!(row.why, Some(Why::Turn | Why::Queue)),
        _ => false,
    }
}

pub(super) fn on_its_way(row: &Row) -> bool {
    matches!(row.state, State::Queued | State::Waiting)
}

pub(super) fn blocks(row: &Row) -> bool {
    match row.state {
        State::Stopped | State::Box | State::Gone => true,
        State::Unsure => row.aside_ms.is_none(),
        _ => false,
    }
}

pub(super) fn still_queued(row: &Row) -> bool {
    row.state != State::Unsure || row.aside_ms.is_none()
}

fn at_the_head(row: &Row) -> bool {
    match row.state {
        State::Sending | State::InQueue => true,
        State::Unsure => row.aside_ms.is_none(),
        _ => false,
    }
}

pub(super) fn by_place(rows: &mut [Row]) {
    rows.sort_by_key(|row| (!at_the_head(row), row.n));
}

pub(super) fn by_press(rows: &mut [Row], now_ms: i64) {
    rows.sort_by_key(|row| {
        let in_front = at_the_head(row) && row.standing(now_ms) != Standing::NotSent;
        (!in_front, row.n)
    });
}

pub(super) fn with_those_ahead(
    rows: Vec<Row>,
    ids: &[String],
    ahead: impl Fn(&Row) -> bool,
) -> Vec<Row> {
    let last = rows
        .iter()
        .filter(|row| ids.contains(&row.id))
        .map(|row| row.n)
        .max();
    let mut rows: Vec<Row> = rows
        .into_iter()
        .filter(|row| ids.contains(&row.id) || (Some(row.n) < last && ahead(row)))
        .collect();
    by_place(&mut rows);
    rows
}
