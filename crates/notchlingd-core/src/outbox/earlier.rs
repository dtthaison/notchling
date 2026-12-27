use super::untyped::Named;
use super::*;

const ROUNDS: usize = 8;
pub(super) const MAY_BE_IN: &str = "That message may already be in the session.";

pub type Looks = Arc<dyn Fn(&Row) -> bool + Send + Sync>;

impl OutboxOps {
    pub fn set_looks(&self, looks: Looks) {
        *lock(&self.looks) = Some(looks);
    }

    fn earlier_is_gone(&self, row: &Row) -> bool {
        let looks = lock(&self.looks).clone();
        looks.is_some_and(|looks| looks(row))
    }

    pub(super) fn settles_earlier(&self, id: &str, named: Named<'_>) -> Result<(), ApiError> {
        for _ in 0..ROUNDS {
            let Some(row) = self.store.get(id).map_err(|_| save_failed())? else {
                return Ok(());
            };
            if !row.copy_may_be_in() || !self.names(&row, named) {
                return Ok(());
            }
            if self.earlier_is_gone(&row) {
                if self.store.forget_earlier(&row).map_err(|_| save_failed())? {
                    return Ok(());
                }
                continue;
            }
            let back = self.store.back_to_unsure(&row, self.now());
            if back.map_err(|_| save_failed())? {
                if let Ok(Some(unsure)) = self.store.get(id) {
                    self.publish_changed(&unsure);
                }
                self.emit_then(&row, OutboxThen::Unsure);
                self.wake_session(&row.session);
                return Err(failed(MAY_BE_IN));
            }
        }
        Err(failed(CHANGED))
    }
}
