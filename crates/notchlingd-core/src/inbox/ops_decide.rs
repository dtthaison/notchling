use super::*;

const DECIDE_WAIT: std::time::Duration = std::time::Duration::from_secs(30);

struct Deciding<'a> {
    ops: &'a InboxOps,
    id: &'a str,
}

impl Drop for Deciding<'_> {
    fn drop(&mut self) {
        if std::thread::panicking() {
            lock(&self.ops.inner).deciding.remove(self.id);
            self.ops.decided.notify_all();
        }
    }
}

impl InboxOps {
    pub(super) fn decide_own(
        &self,
        id: &str,
        action: ActionId,
        by: &str,
        note: Option<&str>,
        on_this_mac: bool,
    ) -> Result<InboxOutcome, ApiError> {
        let mut inner = lock(&self.inner);
        let waited = std::time::Instant::now();
        while inner.deciding.contains_key(id) {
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
            inner.deciding.insert(id.to_string(), false);
            drop(inner);
            let guard = Deciding { ops: self, id };
            let accepted = responder.answered_with(&current, action, by, note);
            let why = if accepted {
                None
            } else {
                responder.refusal_note()
            };
            drop(guard);
            inner = lock(&self.inner);
            let raised_again = inner.deciding.remove(id).unwrap_or(false);
            self.decided.notify_all();
            let latest = inner.book.items().into_iter().find(|item| item.id == id);
            let still_open = latest
                .as_ref()
                .is_some_and(|item| item.state == State::Open);
            if raised_again || !still_open {
                return Self::moved_on(&current, latest, (accepted, raised_again), action);
            }
            if !accepted {
                if let Some(why) = why {
                    let changes: Vec<Change> =
                        inner.book.set_refusal(id, &why).into_iter().collect();
                    inner.send(changes);
                }
                return Ok(refused(&current));
            }
        }
        let now = (self.clock)();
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

    fn moved_on(
        asked: &Item,
        latest: Option<Item>,
        (accepted, raised_again): (bool, bool),
        action: ActionId,
    ) -> Result<InboxOutcome, ApiError> {
        match (accepted, latest) {
            (true, Some(item)) if !raised_again => Ok(InboxOutcome {
                answered: true,
                state: item.state,
                answer: item.answer,
            }),
            (true, _) => Ok(InboxOutcome {
                answered: true,
                state: State::Answered,
                answer: Some(action),
            }),
            (false, Some(item)) => Ok(refused(&item)),
            (false, None) if raised_again => Ok(refused(asked)),
            (false, None) => Err(ApiError::new(ErrorCode::Failed, NO_SUCH_ITEM)),
        }
    }
}
