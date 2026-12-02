use rusqlite::params;
use serde::{Deserialize, Serialize};

use super::{BotStore, StoreError};

pub const MAX_AT_ONCE: u32 = 32;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MarkKind {
    Model,
    Checks,
    Publish,
}

impl MarkKind {
    pub const ALL: [Self; 3] = [Self::Model, Self::Checks, Self::Publish];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Model => "model",
            Self::Checks => "checks",
            Self::Publish => "publish",
        }
    }

    pub fn parse(text: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|kind| kind.as_str() == text)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Mark {
    pub node: String,
    pub kind: MarkKind,
    pub at_once: u32,
}

impl Mark {
    pub fn validate(&self, on: bool, publish_machine: bool) -> Result<(), &'static str> {
        if on && self.kind == MarkKind::Checks && publish_machine {
            return Err("publish_machine");
        }
        if !(1..=MAX_AT_ONCE).contains(&self.at_once) {
            return Err("bad_at_once");
        }
        Ok(())
    }
}

impl BotStore {
    pub fn marks(&self, organization: &str) -> Result<Vec<Mark>, StoreError> {
        let db = self.lock();
        let mut query = db.prepare(
            "SELECT node, kind, at_once FROM bot_marks WHERE organization = ?1 ORDER BY node, kind",
        )?;
        let rows = query.query_map([organization], |row| {
            let kind: String = row.get(1)?;
            let node: String = row.get(0)?;
            let at_once: u32 = row.get(2)?;
            Ok(MarkKind::parse(&kind).map(|kind| Mark {
                node,
                kind,
                at_once,
            }))
        })?;
        let mut marks = Vec::new();
        for row in rows {
            if let Some(mark) = row? {
                marks.push(mark);
            }
        }
        Ok(marks)
    }

    pub fn set_mark(
        &self,
        organization: &str,
        mark: &Mark,
        on: bool,
        now: i64,
    ) -> Result<(), StoreError> {
        let db = self.lock();
        if on {
            db.execute(
                "INSERT INTO bot_marks (organization, node, kind, at_once, set_ms)
                 VALUES (?1, ?2, ?3, ?4, ?5)
                 ON CONFLICT(organization, node, kind)
                 DO UPDATE SET at_once = excluded.at_once, set_ms = excluded.set_ms",
                params![
                    organization,
                    mark.node,
                    mark.kind.as_str(),
                    mark.at_once,
                    now
                ],
            )?;
        } else {
            db.execute(
                "DELETE FROM bot_marks WHERE organization = ?1 AND node = ?2 AND kind = ?3",
                params![organization, mark.node, mark.kind.as_str()],
            )?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn marks_are_scoped_to_the_organization_and_can_be_changed() {
        let db = BotStore::in_memory_for_tests();
        let mut mark = Mark {
            node: "worker".into(),
            kind: MarkKind::Checks,
            at_once: 1,
        };
        assert_eq!(mark.validate(true, true), Err("publish_machine"));
        assert_eq!(mark.validate(false, true), Ok(()));
        db.set_mark("one", &mark, true, 1).unwrap();
        mark.at_once = 2;
        db.set_mark("one", &mark, true, 2).unwrap();
        assert_eq!(db.marks("one").unwrap(), vec![mark.clone()]);
        assert!(db.marks("two").unwrap().is_empty());
        db.set_mark("one", &mark, false, 3).unwrap();
        assert!(db.marks("one").unwrap().is_empty());
    }
}
