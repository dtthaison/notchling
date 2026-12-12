use super::*;

const DECIDE_WAIT: std::time::Duration = std::time::Duration::from_secs(30);

impl InboxOps {
    pub(super) fn decide_own(
        &self,
        id: &str,
        action: ActionId,
        by: &str,
        note: Option<&str>,
        on_this_mac: bool,
    ) -> Result<InboxOutcome, ApiError> {
        let now = (self.clock)();
        let mut inner = lock(&self.inner);
        let waited = std::time::Instant::now();
        while inner.deciding.contains(id) {
            let left = DECIDE_WAIT.saturating_sub(waited.elapsed());
            if left.is_zero() {
                return Err(ApiError::new(ErrorCode::Failed, BEING_ANSWERED));
            }
            inner = self
                .decided
                .wait_timeout(inner, left)
                .unwrap_or_else(|e| e.into_inner())
                .0;
        }
        let current = inner
            .book
            .items()
            .into_iter()
            .find(|item| item.id == id)
            .ok_or_else(|| ApiError::new(ErrorCode::Failed, NO_SUCH_ITEM))?;
        if !on_this_mac && current.stays_on_node() {
            return Err(ApiError::new(ErrorCode::Failed, NO_SUCH_ITEM));
        }
        if current.state != State::Open {
            return Ok(refused(&current));
        }
        if !current.actions.iter().any(|offered| offered.id == action) {
            return Err(bad("The item doesn't offer that action."));
        }
        if allows_secret(&current, action) && !MAY_ALLOW.contains(&by) {
            let what = match current.kind {
                Kind::NodeJoin => "a machine into the cluster",
                _ => "a secret",
            };
            return Err(ApiError::new(
                ErrorCode::Forbidden,
                format!("Only the Mac or a paired phone may allow {what}."),
            ));
        }
        let responder = inner.responders.get(id).cloned();
        if let Some(responder) = responder {
            inner.deciding.insert(id.to_string());
            drop(inner);
            let accepted = responder.answered_with(&current, action, by, note);
            let why = if accepted {
                None
            } else {
                responder.refusal_note()
            };
            inner = lock(&self.inner);
            inner.deciding.remove(id);
            self.decided.notify_all();
            if !accepted {
                if let Some(why) = why {
                    let changes: Vec<Change> = inner.book.set_note(id, &why).into_iter().collect();
                    inner.send(changes);
                }
                return Ok(refused(&current));
            }
        }
        match inner.book.answer_noted(id, action, by, note, now) {
            Ok(change) => {
                inner.note(std::slice::from_ref(&change));
                inner.send(vec![change]);
                inner.responders.remove(id);
                Ok(InboxOutcome {
                    answered: true,
                    state: State::Answered,
                    answer: Some(action),
                })
            }
            Err(_) => Ok(refused(&current)),
        }
    }
}
