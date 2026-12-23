use super::*;

const DAY_MS: i64 = 86_400_000;

impl Dispatcher {
    fn budget_hold(&self, project: &str, now: i64) -> Option<BudgetHold> {
        self.budget.get().and_then(|gate| gate(project, now))
    }

    fn notice_budget(&self, project: &str, resets_at: u64) {
        let fresh = self
            .lock()
            .budgeted
            .insert((project.to_string(), resets_at));
        if fresh {
            self.parts.notices.budget_spent(project, resets_at);
            self.log(BotStep::Noticed, Some(Why::Budget), 1, None);
        }
    }

    fn notice_unknown(&self, project: &str, now: i64) {
        let day = now.div_euclid(DAY_MS);
        let fresh = {
            let mut inner = self.lock();
            inner.budget_unknown.retain(|(_, seen)| *seen >= day);
            inner.budget_unknown.insert((project.to_string(), day))
        };
        if fresh {
            self.parts.notices.budget_unknown(project, day);
            self.log(BotStep::Noticed, Some(Why::Budget), 1, None);
        }
    }

    pub(super) fn check_budget(&self, project: &str, now: i64) -> Result<(), Why> {
        match self.budget_hold(project, now) {
            Some(BudgetHold::Spent(resets_at)) => {
                self.notice_budget(project, resets_at);
                Err(Why::Budget)
            }
            Some(BudgetHold::Unknown) => {
                self.notice_unknown(project, now);
                Err(Why::Budget)
            }
            None => Ok(()),
        }
    }

    pub(super) fn warn_budget(&self, project: &str, now: i64) {
        if let Some(BudgetHold::Spent(resets_at)) = self.budget_hold(project, now) {
            self.notice_budget(project, resets_at);
        }
    }
}

#[cfg(test)]
#[path = "dispatch_budget_tests.rs"]
mod tests;
