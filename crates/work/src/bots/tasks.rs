use rusqlite::params;

use super::model::{Task, TaskStatus};
use super::store::{parsed, BotStore, StoreError};

impl BotStore {
    pub fn add_task(&self, t: &Task) -> Result<(), StoreError> {
        self.lock().execute(
            "INSERT INTO work_tasks (item, id, title, status, ord) VALUES (?1, ?2, ?3, ?4, ?5)
             ON CONFLICT(item, id) DO UPDATE SET title = ?3, status = ?4, ord = ?5",
            params![t.item, t.id, t.title, t.status.as_str(), t.order],
        )?;
        Ok(())
    }

    pub fn set_task_status(
        &self,
        item: &str,
        id: &str,
        status: TaskStatus,
    ) -> Result<bool, StoreError> {
        Ok(self.lock().execute(
            "UPDATE work_tasks SET status = ?3 WHERE item = ?1 AND id = ?2",
            params![item, id, status.as_str()],
        )? > 0)
    }

    pub fn list_tasks(&self, item: &str) -> Result<Vec<Task>, StoreError> {
        let db = self.lock();
        let mut query = db.prepare(
            "SELECT item, id, title, status, ord FROM work_tasks WHERE item = ?1 ORDER BY ord, id",
        )?;
        let rows = query.query_map(params![item], |r| {
            Ok(Task {
                item: r.get(0)?,
                id: r.get(1)?,
                title: r.get(2)?,
                status: parsed(3, TaskStatus::parse(&r.get::<_, String>(3)?))?,
                order: r.get(4)?,
            })
        })?;
        Ok(rows.collect::<Result<_, _>>()?)
    }
}
