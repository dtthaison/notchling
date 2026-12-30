use super::{CodexRuns, Inner, SendError};
use std::sync::Arc;

pub struct MoveGuard {
    inner: Arc<Inner>,
    session: String,
}

impl Drop for MoveGuard {
    fn drop(&mut self) {
        self.inner
            .state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .moving
            .remove(&self.session);
    }
}

impl CodexRuns {
    pub fn is_moving(&self, session: &str) -> bool {
        self.state().moving.contains(session)
    }

    pub fn try_begin_move(&self, session: &str) -> Result<MoveGuard, SendError> {
        let mut state = self.state();
        if state.running.contains_key(session)
            || state.reserved.contains_key(session)
            || state.moving.contains(session)
        {
            return Err(SendError::Busy);
        }
        state.moving.insert(session.to_string());
        Ok(MoveGuard {
            inner: self.inner.clone(),
            session: session.to_string(),
        })
    }
}
