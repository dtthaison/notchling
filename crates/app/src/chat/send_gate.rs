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
    NewChat,
    Other,
}

impl Job {
    pub fn goes_first(self) -> bool {
        matches!(
            self,
            Job::Reply | Job::Pick | Job::Stop | Job::Retry | Job::Resume | Job::NewChat
        )
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Ticket(u64);

#[derive(Debug, Default)]
pub struct SendGate {
    issued: u64,
    flying: Vec<(Ticket, String, Job)>,
    marked: Vec<String>,
    anyway: Vec<String>,
}

impl SendGate {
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

    pub fn removing(&self, row: &str) -> bool {
        self.flying(row, &[Job::Remove])
    }

    pub fn blocked(&self, row: &str) -> bool {
        self.flying
            .iter()
            .any(|(_, of, job)| of == row && job.goes_first())
    }

    pub fn mark(&mut self, row: &str) {
        if !self.marked(row) {
            self.marked.push(row.to_owned());
        }
    }

    pub fn unmark(&mut self, row: &str) {
        self.marked.retain(|of| of != row);
        self.anyway.retain(|of| of != row);
    }

    pub fn mark_anyway(&mut self, row: &str) {
        self.mark(row);
        if !self.anyway(row) {
            self.anyway.push(row.to_owned());
        }
    }

    pub fn anyway(&self, row: &str) -> bool {
        self.anyway.iter().any(|of| of == row)
    }

    pub fn marked(&self, row: &str) -> bool {
        self.marked.iter().any(|of| of == row)
    }

    pub fn free(&self) -> Vec<String> {
        self.marked
            .iter()
            .filter(|row| !self.blocked(row))
            .cloned()
            .collect()
    }

    pub fn rekey(&mut self, from: &str, to: &str) {
        let flying = self.flying.iter_mut().map(|(_, row, _)| row);
        let waiting = self.marked.iter_mut().chain(&mut self.anyway);
        for row in flying.chain(waiting).filter(|row| *row == from) {
            to.clone_into(row);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_request_concerns_only_its_own_session_and_job() {
        let mut gate = SendGate::default();
        gate.start("a", Job::Reply);
        assert!(gate.flying("a", &[Job::Reply]));
        assert!(!gate.flying("a", &[Job::Stop]));
        assert!(!gate.flying("b", &[Job::Reply]));
        assert!(gate.busy("a"));
        assert!(!gate.busy("b"));
    }

    #[test]
    fn ending_one_request_leaves_the_others_flying() {
        let mut gate = SendGate::default();
        let reply = gate.start("a", Job::Reply);
        let stop = gate.start("a", Job::Stop);
        gate.end(stop);
        assert!(gate.flying("a", &[Job::Reply]));
        assert!(!gate.flying("a", &[Job::Stop]));
        gate.end(reply);
        assert!(!gate.busy("a"));
    }

    #[test]
    fn a_marked_session_is_free_after_each_request_that_goes_first() {
        for job in [
            Job::Reply,
            Job::Pick,
            Job::Stop,
            Job::Retry,
            Job::Resume,
            Job::NewChat,
        ] {
            let mut gate = SendGate::default();
            let ticket = gate.start("a", job);
            gate.mark("a");
            assert!(gate.blocked("a"), "{job:?}");
            assert!(gate.free().is_empty(), "{job:?}");
            gate.end(ticket);
            assert_eq!(gate.free(), ["a"], "{job:?}");
        }
    }

    #[test]
    fn other_requests_and_other_sessions_hold_nothing() {
        let mut gate = SendGate::default();
        for job in [
            Job::Outbox,
            Job::Rename,
            Job::Remove,
            Job::Return,
            Job::Other,
        ] {
            gate.start("a", job);
        }
        gate.start("b", Job::Reply);
        gate.mark("a");
        assert!(!gate.blocked("a"));
        assert_eq!(gate.free(), ["a"]);
    }

    #[test]
    fn a_session_is_free_after_the_last_request_ahead_of_it() {
        let mut gate = SendGate::default();
        let stop = gate.start("a", Job::Stop);
        let pick = gate.start("a", Job::Pick);
        gate.mark("a");
        gate.end(stop);
        assert!(gate.free().is_empty());
        gate.end(pick);
        assert_eq!(gate.free(), ["a"]);
    }

    #[test]
    fn a_session_is_marked_once() {
        let mut gate = SendGate::default();
        gate.mark("a");
        gate.mark("a");
        gate.mark("b");
        assert_eq!(gate.free(), ["a", "b"]);
        gate.unmark("a");
        assert!(!gate.marked("a"));
        assert!(gate.marked("b"));
    }

    #[test]
    fn sending_anyway_lasts_as_long_as_the_mark() {
        let mut gate = SendGate::default();
        gate.mark_anyway("draft");
        gate.rekey("draft", "real");
        assert!(gate.marked("real"));
        assert!(gate.anyway("real"));
        assert!(!gate.anyway("draft"));
        gate.unmark("real");
        assert!(!gate.anyway("real"));
    }

    #[test]
    fn a_renamed_session_keeps_its_requests_and_its_mark() {
        let mut gate = SendGate::default();
        let first = gate.start("draft", Job::Reply);
        gate.mark("draft");
        gate.rekey("draft", "real");
        assert!(gate.flying("real", &[Job::Reply]));
        assert!(gate.marked("real"));
        assert!(!gate.marked("draft"));
        gate.end(first);
        assert_eq!(gate.free(), ["real"]);
    }
}
