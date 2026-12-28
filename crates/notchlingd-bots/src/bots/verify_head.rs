use super::{is_open_issue, Hold, Target, Verifier, Why};
use notchling_work::bots::verdict_state::VerdictRow;
use notchling_work::bots::verify::{issue_hash, Outcome};
use std::sync::mpsc::channel;
use std::time::Duration;

const LONGEST_WAIT: Duration = Duration::from_secs(30 * 60);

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
        let Ok(issue) = self.read(target, number) else {
            return HeadVerdict::Failed;
        };
        let hash = issue_hash(&issue.title_hash, &issue.body_hash);
        if let Some(row) = stored {
            if row.issue_hash == hash && row.outcome != Outcome::Failed.as_str() {
                return HeadVerdict::Row(Box::new(row));
            }
        }
        if !is_open_issue(&issue) {
            return HeadVerdict::Gone;
        }
        if !self.claim(target, number, true) {
            return HeadVerdict::Busy;
        }
        let hold = Hold::new(self.me.clone(), &target.repo, number);
        if self.room(target, &issue, None).is_err() {
            return HeadVerdict::Busy;
        }
        let (done, answer) = channel();
        self.enqueue(target, issue, Why::Head, hold, move |found| {
            let _ = done.send(found);
        });
        answer
            .recv_timeout(LONGEST_WAIT)
            .unwrap_or(HeadVerdict::Busy)
    }
}
