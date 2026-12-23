use crate::bots_ops::BotsOps;
use notchling_local_api::topics;
use serde_json::json;

const MUTATING: [&str; 12] = [
    "work.propose",
    "work.task.add",
    "work.task.update",
    "work.note",
    "work.report",
    "work.stop",
    "work.park",
    "work.approve",
    "work.reject",
    "work.retry",
    "work.priority.set",
    "work.steer",
];

pub(crate) fn changes(op: &str) -> bool {
    MUTATING.contains(&op)
}

impl BotsOps {
    pub(crate) fn announce(&self, id: &str) {
        let Some(room) = self.room.get() else {
            return;
        };
        let Ok(Some(item)) = self.store.get_item(id) else {
            return;
        };
        if let Ok(view) = self.view_of(&item, true) {
            room.publish(
                topics::WORK,
                topics::WORK_CHANGED,
                &json!({"id": item.id, "rev": item.rev, "item": view}),
            );
        }
        let mut owners: Vec<String> = Vec::new();
        if let Some(session) = item
            .proposed_by
            .as_deref()
            .and_then(|by| by.strip_prefix("session:"))
        {
            owners.push(session.to_string());
        }
        if let Ok(Some(lease)) = self.store.lease(&item.id) {
            if let Ok(bound) = self.store.run_sessions(&lease.holder) {
                owners.extend(bound.into_iter().map(|b| b.session));
            }
        }
        owners.sort();
        owners.dedup();
        let data =
            json!({"item": item.id, "state": item.state.as_text(), "shown": item.state.shown()});
        for owner in owners {
            room.publish_to(&owner, topics::MINE_WORK, topics::WORK_CHANGED, &data);
        }
    }
}
