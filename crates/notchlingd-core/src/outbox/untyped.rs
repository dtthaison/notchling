use super::*;
use notchling_engine::contract::WhenSending;

const PULLED_REST_MS: i64 = 10_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Phase {
    Open,
    Typed,
    TakenBack,
}

struct Joint {
    own: Row,
    others: Vec<Row>,
}

#[derive(Default)]
pub struct Untyped {
    sends: HashMap<String, Phase>,
    joints: HashMap<String, Joint>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Named<'a> {
    Id,
    Words(&'a str),
    Whole,
}

impl<'a> Named<'a> {
    pub(super) fn by(from: Option<&'a str>) -> Named<'a> {
        from.map_or(Named::Id, Named::Words)
    }

    fn parts(self, joint: Option<&Joint>) -> bool {
        joint.is_some_and(|joint| match self {
            Named::Id => true,
            Named::Words(words) => words == joint.own.text,
            Named::Whole => false,
        })
    }
}

pub(crate) struct OpenSend<'a> {
    ops: &'a OutboxOps,
    id: String,
}

impl OpenSend<'_> {
    pub(crate) fn was_taken_back(self) -> bool {
        lock(&self.ops.untyped).sends.remove(&self.id) == Some(Phase::TakenBack)
    }
}

impl Drop for OpenSend<'_> {
    fn drop(&mut self) {
        lock(&self.ops.untyped).sends.remove(&self.id);
    }
}

impl OutboxOps {
    pub(crate) fn open_send(&self, row: &Row) -> Option<OpenSend<'_>> {
        if row.tool.when_sending() != WhenSending::UntilTyped {
            return None;
        }
        lock(&self.untyped)
            .sends
            .insert(row.id.clone(), Phase::Open);
        Some(OpenSend {
            ops: self,
            id: row.id.clone(),
        })
    }

    pub(crate) fn begin_typing(&self, row: &Row) -> bool {
        let shown = self.waits_for_its_session(row);
        match lock(&self.untyped).sends.get_mut(&row.id) {
            Some(Phase::TakenBack) => return false,
            Some(phase) => *phase = Phase::Typed,
            None => return true,
        }
        if shown {
            self.publish_changed(row);
        }
        true
    }

    pub(crate) fn taken_back(&self, row: &Row) -> bool {
        lock(&self.untyped).sends.get(&row.id) == Some(&Phase::TakenBack)
    }

    pub(super) fn waits_for_its_session(&self, row: &Row) -> bool {
        row.state == State::Sending
            && self.shown(&row.id) == Some(Why::Waking)
            && lock(&self.untyped).sends.get(&row.id) == Some(&Phase::Open)
    }

    pub(crate) fn join(&self, taken: &Row, now: i64) -> Vec<Row> {
        let mut untyped = lock(&self.untyped);
        let others = self.store.join_behind(&taken.id, now).unwrap_or_default();
        untyped.joints.remove(&taken.id);
        let comes_back = taken.tool.when_sending() != WhenSending::Committed;
        if comes_back && !others.is_empty() {
            let joint = Joint {
                own: taken.clone(),
                others: others.clone(),
            };
            untyped.joints.insert(taken.id.clone(), joint);
        }
        others
    }

    pub(super) fn forget_joint(&self, id: &str) {
        lock(&self.untyped).joints.remove(id);
    }

    fn part(&self, untyped: &mut Untyped, id: &str) -> Result<Vec<Row>, ApiError> {
        let Some(Joint { own, others }) = untyped.joints.get(id) else {
            return Ok(Vec::new());
        };
        let now = self.now();
        let held = (id, now + PULLED_REST_MS);
        let parted = self.store.part(own, others, held, now);
        if !parted.map_err(|_| save_failed())? {
            return Ok(Vec::new());
        }
        let joint = untyped.joints.remove(id);
        Ok(joint.map_or_else(Vec::new, |joint| joint.others))
    }

    pub(super) fn names(&self, row: &Row, named: Named<'_>) -> bool {
        match named {
            Named::Words(words) if words != row.text => {
                named.parts(lock(&self.untyped).joints.get(&row.id))
            }
            _ => true,
        }
    }

    fn publish_parted(&self, id: &str, others: &[Row]) {
        for id in std::iter::once(id).chain(others.iter().map(|row| row.id.as_str())) {
            if let Ok(Some(row)) = self.store.get(id) {
                self.publish_changed(&row);
            }
        }
    }

    pub(super) fn part_waiting(&self, id: &str, named: Named<'_>) -> Result<bool, ApiError> {
        let mut untyped = lock(&self.untyped);
        if !named.parts(untyped.joints.get(id)) {
            return Ok(false);
        }
        let others = self.part(&mut untyped, id)?;
        drop(untyped);
        if others.is_empty() {
            return Ok(false);
        }
        self.publish_parted(id, &others);
        Ok(true)
    }

    pub(super) fn pull_untyped(&self, id: &str, named: Named<'_>) -> Result<bool, ApiError> {
        let mut untyped = lock(&self.untyped);
        if untyped.sends.get(id) != Some(&Phase::Open) {
            return Ok(false);
        }
        let row = self.store.get(id).map_err(|_| save_failed())?;
        let Some(row) = row.filter(|row| row.state == State::Sending) else {
            return Ok(false);
        };
        let parts = named.parts(untyped.joints.get(id));
        if matches!(named, Named::Words(words) if words != row.text) && !parts {
            return Err(failed(CHANGED));
        }
        let now = self.now();
        let tries = row.tries.saturating_sub(1);
        let back = self.store.untake(id, row.clear_box, tries, now);
        if back.map_err(|_| save_failed())? != Change::Done {
            return Ok(false);
        }
        untyped.sends.insert(id.to_string(), Phase::TakenBack);
        let others = match parts {
            true => self.part(&mut untyped, id)?,
            false => Vec::new(),
        };
        if others.is_empty() {
            let _ = self.store.hold(id, Some(now + PULLED_REST_MS), now);
            return Ok(true);
        }
        drop(untyped);
        self.publish_parted(id, &others);
        Ok(true)
    }

    pub(super) fn change_untyped(
        &self,
        id: &str,
        whose: &Whose,
        (from, takes): (Option<&str>, bool),
        change: impl Fn() -> Result<Change, String>,
    ) -> Result<Change, ApiError> {
        match self.change(id, whose, &change)? {
            Change::Busy if self.pull_untyped(id, Named::by(from))? => {
                if takes {
                    self.settles_earlier(id, Named::by(from))?;
                }
                self.change(id, whose, &change)
            }
            done => Ok(done),
        }
    }
}
