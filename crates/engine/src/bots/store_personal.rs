use rusqlite::{params, OptionalExtension};

use super::personal::state::{BotState, SoulVersion};
use super::store::{BotStore, StoreError};

pub const PERSONAL_KIND: &str = "personal";
pub const PROJECT_KIND: &str = "project";

pub fn personal_project(organization: &str) -> String {
    format!("{PERSONAL_KIND}:{organization}")
}

impl BotStore {
    pub fn save_personal(
        &self,
        organization: &str,
        bot: &str,
        st: &BotState,
    ) -> Result<(), StoreError> {
        let project = personal_project(organization);
        let mut db = self.lock();
        let tx = db.transaction()?;
        tx.execute(
            "INSERT INTO bot_instances
                 (bot, project, organization, level, follow, template_id, template_version,
                  template_hash, kind, paused, installed_hash, installed_ms, installed_by)
             VALUES (?1, ?2, ?3, 'active', 'pin', ?4, 0, ?5, ?4, ?6, ?5, ?7, ?8)
             ON CONFLICT(bot, project) DO UPDATE SET
                 template_hash = ?5, kind = ?4, paused = ?6,
                 installed_hash = ?5, installed_ms = ?7, installed_by = ?8",
            params![
                bot,
                project,
                organization,
                PERSONAL_KIND,
                st.installed_hash,
                st.paused,
                st.installed_at,
                st.installed_by
            ],
        )?;
        tx.execute(
            "DELETE FROM bot_souls WHERE bot = ?1 AND project = ?2",
            params![bot, project],
        )?;
        for v in &st.soul {
            tx.execute(
                "INSERT INTO bot_souls (bot, project, n, sha256, by, at_ms, text, avatar)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
                params![bot, project, v.n, v.sha256, v.by, v.at, v.text, v.avatar],
            )?;
        }
        tx.commit()?;
        Ok(())
    }

    pub fn load_personal(
        &self,
        organization: &str,
        bot: &str,
    ) -> Result<Option<BotState>, StoreError> {
        let project = personal_project(organization);
        let db = self.lock();
        let head = db
            .query_row(
                "SELECT installed_hash, installed_ms, installed_by, paused FROM bot_instances
                 WHERE bot = ?1 AND project = ?2 AND kind = ?3",
                params![bot, project, PERSONAL_KIND],
                |r| {
                    Ok(BotState {
                        installed_hash: r.get::<_, Option<String>>(0)?.unwrap_or_default(),
                        installed_at: r.get::<_, Option<i64>>(1)?.unwrap_or_default(),
                        installed_by: r.get::<_, Option<String>>(2)?.unwrap_or_default(),
                        paused: r.get(3)?,
                        soul: Vec::new(),
                    })
                },
            )
            .optional()?;
        let Some(mut st) = head else {
            return Ok(None);
        };
        let mut query = db.prepare(
            "SELECT n, sha256, by, at_ms, text, avatar FROM bot_souls
             WHERE bot = ?1 AND project = ?2 ORDER BY n",
        )?;
        let souls = query.query_map(params![bot, project], |r| {
            Ok(SoulVersion {
                n: r.get(0)?,
                sha256: r.get(1)?,
                by: r.get(2)?,
                at: r.get(3)?,
                text: r.get(4)?,
                avatar: r.get(5)?,
            })
        })?;
        st.soul = souls.collect::<Result<_, _>>()?;
        Ok(Some(st))
    }

    pub fn list_personal(&self) -> Result<Vec<(String, String)>, StoreError> {
        let db = self.lock();
        let mut query = db.prepare(
            "SELECT organization, bot FROM bot_instances WHERE kind = ?1
             ORDER BY organization, bot",
        )?;
        let rows = query.query_map(params![PERSONAL_KIND], |r| Ok((r.get(0)?, r.get(1)?)))?;
        Ok(rows.collect::<Result<_, _>>()?)
    }
}
