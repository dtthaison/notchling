use super::checks::Checks;
use super::machine::{idle, judge_run, Command, Judged, Landing, Observation, Phase, Run, State};
use super::types::{Eject, Member};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Tested {
    pub len: usize,
    pub sha: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Probe {
    Building { n: u64, len: usize },
    Testing { run: Run, len: usize },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Bisect {
    pub base: String,
    pub members: Vec<Member>,
    pub lo: usize,
    pub hi: usize,
    pub best: Option<Tested>,
    pub probe: Probe,
    pub failed: Vec<String>,
}

impl State {
    pub(super) fn start_bisect(
        &mut self,
        base: String,
        members: Vec<Member>,
        failed: Vec<String>,
    ) -> Vec<Command> {
        let hi = members.len();
        self.next_probe(Bisect {
            base,
            members,
            lo: 0,
            hi,
            best: None,
            probe: Probe::Building { n: 0, len: 0 },
            failed,
        })
    }

    pub(super) fn on_bisect(&mut self, bisect: Bisect, obs: Observation) -> Vec<Command> {
        match (bisect.probe.clone(), obs) {
            (
                Probe::Building { n, len },
                Observation::Built {
                    sha, included, now, ..
                },
            ) => self.probe_built(bisect, (n, len), sha, &included, now),
            (Probe::Building { .. }, Observation::BuildFailed { reason }) => idle(&reason),
            (Probe::Testing { run, len }, Observation::Checks { result, .. }) => {
                self.probe_checked(bisect, run, len, result)
            }
            (Probe::Testing { run, len }, Observation::Retried { names, result }) => {
                self.probe_checked(bisect, super::machine::retried(run, names), len, result)
            }
            _ => {
                self.phase = Phase::Bisecting(bisect);
                vec![Command::Wait]
            }
        }
    }

    fn next_probe(&mut self, mut bisect: Bisect) -> Vec<Command> {
        let len = (bisect.lo + bisect.hi) / 2;
        let sub = match bisect.members.get(..len) {
            Some(sub) if len > 0 => sub.to_vec(),
            _ => return idle("bisect range is empty"),
        };
        let n = self.take_number();
        bisect.probe = Probe::Building { n, len };
        let base = bisect.base.clone();
        self.phase = Phase::Bisecting(bisect);
        vec![Command::Build {
            n,
            base,
            members: sub,
        }]
    }

    fn probe_built(
        &mut self,
        mut bisect: Bisect,
        (n, len): (u64, usize),
        sha: String,
        included: &[u64],
        now: u64,
    ) -> Vec<Command> {
        let Some(sub) = bisect.members.get(..len) else {
            return idle("bisect range is empty");
        };
        let whole = !sha.is_empty()
            && included.len() == len
            && sub.iter().all(|m| included.contains(&m.number));
        if !whole {
            return idle("a bisect build lost a member");
        }
        let run = Run {
            n,
            base: bisect.base.clone(),
            members: sub.to_vec(),
            candidate: sha,
            pushed_at: now,
            retried: Vec::new(),
            rerun: false,
        };
        bisect.probe = Probe::Testing { run, len };
        self.phase = Phase::Bisecting(bisect);
        vec![Command::Wait]
    }

    fn probe_checked(
        &mut self,
        mut bisect: Bisect,
        mut run: Run,
        len: usize,
        result: Checks,
    ) -> Vec<Command> {
        match judge_run(&mut run, result) {
            Judged::Pending => {
                bisect.probe = Probe::Testing { run, len };
                self.phase = Phase::Bisecting(bisect);
                vec![Command::Wait]
            }
            Judged::Rerun(names) => {
                let cmd = Command::Rerun {
                    sha: run.candidate.clone(),
                    names,
                };
                bisect.probe = Probe::Testing { run, len };
                self.phase = Phase::Bisecting(bisect);
                vec![cmd]
            }
            Judged::Flake => self.flake(run),
            Judged::TimedOut(names) => self.timed_out(&names),
            Judged::Green => {
                bisect.lo = len;
                bisect.best = Some(Tested {
                    len,
                    sha: run.candidate,
                });
                self.narrow(bisect)
            }
            Judged::Failed(names) => {
                bisect.hi = len;
                bisect.failed = names;
                self.narrow(bisect)
            }
        }
    }

    fn narrow(&mut self, bisect: Bisect) -> Vec<Command> {
        if bisect.hi.saturating_sub(bisect.lo) <= 1 {
            self.conclude(bisect)
        } else {
            self.next_probe(bisect)
        }
    }

    fn conclude(&mut self, bisect: Bisect) -> Vec<Command> {
        let k = bisect.members.len();
        let Some(culprit) = bisect.hi.checked_sub(1).and_then(|i| bisect.members.get(i)) else {
            return idle("bisect found nothing");
        };
        let eject = Eject {
            number: culprit.number,
            head: culprit.head.clone(),
            reason: format!("broke {} in a batch of {k}", bisect.failed.join(", ")),
        };
        let Some(best) = bisect.best else {
            self.failures_in_row = 0;
            self.last = Some(format!("#{} broke the batch", eject.number));
            return self.record_ejects(&[eject]);
        };
        let members = bisect.members.get(..bisect.lo).unwrap_or_default().to_vec();
        if self.blocked(&members) {
            return idle("held");
        }
        let cmd = Command::Land {
            base: bisect.base.clone(),
            sha: best.sha.clone(),
            members: members.clone(),
        };
        self.phase = Phase::Landing(Landing {
            base: bisect.base,
            sha: best.sha,
            members,
            then: vec![eject],
            bisected: true,
            waited: 0,
            ground: None,
        });
        vec![cmd]
    }
}
