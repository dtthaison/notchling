use super::{Hold, Refusal, Target, Verifier};
use notchling_engine::bots::verdict_state::VerdictRow;
use notchling_engine::bots::verify::{issue_hash, Outcome};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HeadVerdict {
    Row(Box<VerdictRow>),
    Gone,
    Busy,
    Failed,
}

impl Verifier {
    pub fn verify_head(&self, target: &Target, number: u64) -> HeadVerdict {
        let stored = self
            .store
            .verdict(&target.repo.full(), number)
            .ok()
            .flatten();
        let issue = match self.fetch(target, number) {
            Ok(issue) => issue,
            Err(Refusal::NotOpen) => {
                return stored.map_or(HeadVerdict::Gone, |row| HeadVerdict::Row(Box::new(row)))
            }
            Err(_) => return HeadVerdict::Failed,
        };
        let hash = issue_hash(&issue.title_hash, &issue.body_hash);
        if let Some(row) = stored {
            if row.issue_hash == hash && row.outcome != Outcome::Failed.as_str() {
                return HeadVerdict::Row(Box::new(row));
            }
        }
        if !self.claim(target, number) {
            return HeadVerdict::Busy;
        }
        let _hold = Hold::new(self.me.clone(), &target.repo, number);
        if self.admit(target, &issue, None, None).is_err() {
            return HeadVerdict::Busy;
        }
        HeadVerdict::Row(Box::new(self.judge_and_store(target, &issue)))
    }
}
