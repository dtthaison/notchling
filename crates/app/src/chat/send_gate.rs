#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Job {
    Reply,
    Pick,
    Stop,
    Outbox,
    Retry,
    Rename,
    Resume,
    Remove,
    Return,
    Other,
}

impl Job {
    pub fn goes_first(self) -> bool {
        matches!(
            self,
            Job::Reply | Job::Pick | Job::Stop | Job::Retry | Job::Resume | Job::Return
        )
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Ticket(u64);

#[derive(Debug)]
pub struct SendGate<T> {
    issued: u64,
    flying: Vec<(Ticket, String, Job)>,
    held: Vec<(String, T)>,
}

impl<T> Default for SendGate<T> {
    fn default() -> SendGate<T> {
        SendGate {
            issued: 0,
            flying: Vec::new(),
            held: Vec::new(),
        }
    }
}

impl<T> SendGate<T> {
    pub fn start(&mut self, row: &str, job: Job) -> Ticket {
        self.issued += 1;
        let ticket = Ticket(self.issued);
        self.flying.push((ticket, row.to_owned(), job));
        ticket
    }

    pub fn end(&mut self, ticket: Ticket) {
        self.flying.retain(|(flying, _, _)| *flying != ticket);
    }

    pub fn flying(&self, row: &str, jobs: &[Job]) -> bool {
        self.flying
            .iter()
            .any(|(_, of, job)| of == row && jobs.contains(job))
    }

    pub fn busy(&self, row: &str) -> bool {
        self.flying.iter().any(|(_, of, _)| of == row)
    }

    pub fn blocked(&self, row: &str) -> bool {
        self.flying
            .iter()
            .any(|(_, of, job)| of == row && job.goes_first())
    }

    pub fn hold(&mut self, row: &str, item: T) {
        self.held.push((row.to_owned(), item));
    }

    pub fn held(&self, row: &str) -> usize {
        self.held.iter().filter(|(of, _)| of == row).count()
    }

    pub fn release(&mut self, row: &str) -> Option<T> {
        if self.blocked(row) {
            return None;
        }
        let at = self.held.iter().position(|(of, _)| of == row)?;
        Some(self.held.remove(at).1)
    }

    pub fn rekey(&mut self, from: &str, to: &str) {
        let flying = self.flying.iter_mut().map(|(_, row, _)| row);
        let held = self.held.iter_mut().map(|(row, _)| row);
        for row in flying.chain(held).filter(|row| *row == from) {
            to.clone_into(row);
        }
    }

    pub fn waiting_rows(&self) -> Vec<String> {
        let mut rows: Vec<String> = self.held.iter().map(|(row, _)| row.clone()).collect();
        rows.sort();
        rows.dedup();
        rows
    }

    pub fn take_held(&mut self, row: &str) -> Vec<T> {
        let (taken, kept): (Vec<_>, Vec<_>) = std::mem::take(&mut self.held)
            .into_iter()
            .partition(|(of, _)| of == row);
        self.held = kept;
        taken.into_iter().map(|(_, item)| item).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn gate() -> SendGate<&'static str> {
        SendGate::default()
    }

    #[test]
    fn a_request_concerns_only_its_own_session_and_job() {
        let mut gate = gate();
        gate.start("a", Job::Reply);
        assert!(gate.flying("a", &[Job::Reply]));
        assert!(!gate.flying("a", &[Job::Stop]));
        assert!(!gate.flying("b", &[Job::Reply]));
        assert!(gate.busy("a"));
        assert!(!gate.busy("b"));
    }

    #[test]
    fn ending_one_request_leaves_the_others_flying() {
        let mut gate = gate();
        let reply = gate.start("a", Job::Reply);
        let stop = gate.start("a", Job::Stop);
        gate.end(stop);
        assert!(gate.flying("a", &[Job::Reply]));
        assert!(!gate.flying("a", &[Job::Stop]));
        gate.end(reply);
        assert!(!gate.busy("a"));
    }

    #[test]
    fn held_messages_leave_in_the_order_typed_one_reply_at_a_time() {
        let mut gate = gate();
        let first = gate.start("a", Job::Reply);
        gate.hold("a", "two");
        gate.hold("b", "elsewhere");
        gate.hold("a", "three");
        assert_eq!(gate.held("a"), 2);
        assert_eq!(gate.release("a"), None);
        gate.end(first);
        assert_eq!(gate.release("a"), Some("two"));
        let second = gate.start("a", Job::Reply);
        assert_eq!(gate.release("a"), None);
        gate.end(second);
        assert_eq!(gate.release("a"), Some("three"));
        assert_eq!(gate.release("a"), None);
        assert_eq!(gate.held("b"), 1);
    }

    #[test]
    fn a_message_waits_for_each_request_that_changes_what_it_would_meet() {
        for job in [
            Job::Reply,
            Job::Pick,
            Job::Stop,
            Job::Retry,
            Job::Resume,
            Job::Return,
        ] {
            let mut gate = gate();
            let ticket = gate.start("a", job);
            gate.hold("a", "two");
            assert!(gate.blocked("a"), "{job:?}");
            assert_eq!(gate.release("a"), None, "{job:?}");
            gate.end(ticket);
            assert_eq!(gate.release("a"), Some("two"), "{job:?}");
            assert_eq!(gate.release("a"), None, "{job:?}");
        }
    }

    #[test]
    fn a_message_does_not_wait_for_other_requests() {
        for job in [Job::Outbox, Job::Rename, Job::Remove, Job::Other] {
            let mut gate = gate();
            gate.start("a", job);
            gate.hold("a", "two");
            assert!(!gate.blocked("a"), "{job:?}");
            assert_eq!(gate.release("a"), Some("two"), "{job:?}");
        }
    }

    #[test]
    fn another_sessions_requests_never_hold_a_message() {
        let mut gate = gate();
        for job in [Job::Reply, Job::Pick, Job::Stop] {
            gate.start("b", job);
        }
        gate.hold("a", "two");
        assert!(!gate.blocked("a"));
        assert_eq!(gate.release("a"), Some("two"));
    }

    #[test]
    fn a_message_waits_for_the_last_of_the_requests_ahead_of_it() {
        let mut gate = gate();
        let stop = gate.start("a", Job::Stop);
        let pick = gate.start("a", Job::Pick);
        gate.hold("a", "two");
        gate.end(stop);
        assert_eq!(gate.release("a"), None);
        gate.end(pick);
        assert_eq!(gate.release("a"), Some("two"));
    }

    #[test]
    fn a_renamed_session_keeps_its_requests_and_held_messages() {
        let mut gate = gate();
        let first = gate.start("draft", Job::Reply);
        gate.hold("draft", "two");
        gate.rekey("draft", "real");
        assert!(gate.flying("real", &[Job::Reply]));
        assert_eq!(gate.held("real"), 1);
        assert_eq!(gate.held("draft"), 0);
        gate.end(first);
        assert_eq!(gate.release("real"), Some("two"));
    }

    #[test]
    fn taking_back_a_sessions_messages_keeps_their_order_and_leaves_the_rest() {
        let mut gate = gate();
        gate.hold("b", "other");
        gate.hold("a", "two");
        gate.hold("a", "three");
        assert_eq!(gate.waiting_rows(), ["a", "b"]);
        assert_eq!(gate.take_held("a"), ["two", "three"]);
        assert_eq!(gate.held("a"), 0);
        assert_eq!(gate.held("b"), 1);
    }
}
