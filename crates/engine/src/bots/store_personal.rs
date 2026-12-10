use rusqlite::{params, OptionalExtension};

use super::personal::state::{BotState, SoulVersion};
use super::store::{BotStore, StoreError};

impl BotStore {
    pub fn save_personal(
        &self,
        organization: &str,
        bot: &str,
        st: &BotState,
    ) -> Result<(), StoreError> {
        let mut db = self.lock();
        let tx = db.transaction()?;
        tx.execute(
            "INSERT INTO bot_personal
                 (organization, bot, installed_hash, installed_ms, installed_by, paused)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)
             ON CONFLICT(organization, bot) DO UPDATE SET
                 installed_hash = ?3, installed_ms = ?4, installed_by = ?5, paused = ?6",
            params![
                organization,
                bot,
                st.installed_hash,
                st.installed_at,
                st.installed_by,
                st.paused
            ],
        )?;
        tx.execute(
            "DELETE FROM bot_souls WHERE organization = ?1 AND bot = ?2",
            params![organization, bot],
        )?;
        for v in &st.soul {
            tx.execute(
                "INSERT INTO bot_souls (organization, bot, n, sha256, by, at_ms, text, avatar)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
                params![
                    organization,
                    bot,
                    v.n,
                    v.sha256,
                    v.by,
                    v.at,
                    v.text,
                    v.avatar
                ],
            )?;
        }
        tx.commit()?;
        Ok(())
    }

    pub fn remove_personal(&self, organization: &str, bot: &str) -> Result<(), StoreError> {
        let mut db = self.lock();
        let tx = db.transaction()?;
        tx.execute(
            "DELETE FROM bot_souls WHERE organization = ?1 AND bot = ?2",
            params![organization, bot],
        )?;
        tx.execute(
            "DELETE FROM bot_personal WHERE organization = ?1 AND bot = ?2",
            params![organization, bot],
        )?;
        tx.commit()?;
        Ok(())
    }

    pub fn load_personal(
        &self,
        organization: &str,
        bot: &str,
    ) -> Result<Option<BotState>, StoreError> {
        let db = self.lock();
        let head = db
            .query_row(
                "SELECT installed_hash, installed_ms, installed_by, paused FROM bot_personal
                 WHERE organization = ?1 AND bot = ?2",
                params![organization, bot],
                |r| {
                    Ok(BotState {
                        installed_hash: r.get(0)?,
                        installed_at: r.get(1)?,
                        installed_by: r.get(2)?,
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
             WHERE organization = ?1 AND bot = ?2 ORDER BY n",
        )?;
        let souls = query.query_map(params![organization, bot], |r| {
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
        let mut query =
            db.prepare("SELECT organization, bot FROM bot_personal ORDER BY organization, bot")?;
        let rows = query.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?;
        Ok(rows.collect::<Result<_, _>>()?)
    }
}
