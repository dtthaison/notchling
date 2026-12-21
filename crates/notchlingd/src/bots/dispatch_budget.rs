use super::*;

impl Dispatcher {
    fn spent_until(&self, project: &str, now: i64) -> Option<u64> {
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

    pub(super) fn check_budget(&self, project: &str, now: i64) -> Result<(), Why> {
        match self.spent_until(project, now) {
            Some(resets_at) => {
                self.notice_budget(project, resets_at);
                Err(Why::Budget)
            }
            None => Ok(()),
        }
    }

    pub(super) fn warn_budget(&self, project: &str, now: i64) {
        if let Some(resets_at) = self.spent_until(project, now) {
            self.notice_budget(project, resets_at);
        }
    }
}

#[cfg(test)]
#[path = "dispatch_budget_tests.rs"]
mod tests;
