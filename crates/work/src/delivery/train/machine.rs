use super::checks::Checks;
use super::landed::Ground;
use super::queue::{queue, select, Holds, Sizing};
use super::types::{Eject, Flaky, Member, ReadyPull, Refusal};
use crate::delivery::config::Train;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

pub use super::machine_bisect::{Bisect, Probe, Tested};

const FAILURES_TO_HOLD: u32 = 3;
const FLAKES_TO_HOLD: u32 = 3;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Run {
    pub n: u64,
    pub base: String,
    pub members: Vec<Member>,
    pub candidate: String,
    pub pushed_at: u64,
    pub retried: Vec<String>,
    pub rerun: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Landing {
    pub base: String,
    pub sha: String,
    pub members: Vec<Member>,
    pub then: Vec<Eject>,
    pub bisected: bool,
    #[serde(default)]
    pub waited: u64,
    #[serde(default)]
    pub ground: Option<Ground>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Tip {
    pub sha: String,
    pub mark: u64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Phase {
    Idle,
    Building {
        n: u64,
        base: String,
        members: Vec<Member>,
    },
    Testing(Run),
    Diagnosing(Run),
    Bisecting(Bisect),
    Landing(Landing),
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct State {
    pub next: u64,
    pub sizing: Sizing,
    pub phase: Phase,
    pub ejected: BTreeMap<u64, String>,
    pub holds: Holds,
    pub priority: BTreeSet<u64>,
    pub flakes_in_row: u32,
    pub failures_in_row: u32,
    pub landed: u64,
    pub last: Option<String>,
    #[serde(default)]
    pub tip: Option<Tip>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Observation {
    Ready {
        main: String,
        pulls: Vec<ReadyPull>,
        now: u64,
    },
    Built {
        sha: String,
        included: Vec<u64>,
        ejected: Vec<Eject>,
        now: u64,
    },
    BuildFailed {
        reason: String,
    },
    Checks {
        result: Checks,
        now: u64,
    },
    Retried {
        names: Vec<String>,
        result: Checks,
    },
    Diagnosed {
        flaky: Vec<Flaky>,
    },
    Landed,
    MainMoved,
    Waits {
        now: u64,
    },
    Cleared(Ground),
    NotAllowed {
        reason: String,
    },
    Refused {
        refusals: Vec<Refusal>,
    },
}

#[derive(Clone, Debug, PartialEq)]
pub enum Command {
    Idle {
        why: String,
    },
    Wait,
    Build {
        n: u64,
        base: String,
        members: Vec<Member>,
    },
    Rerun {
        sha: String,
        names: Vec<String>,
    },
    Diagnose {
        sha: String,
        names: Vec<String>,
    },
    Land {
        base: String,
        sha: String,
        members: Vec<Member>,
    },
    Eject(Eject),
    Quarantine {
        flaky: Vec<Flaky>,
    },
}

pub(super) enum Judged {
    Pending,
    Green,
    Flake,
    Rerun(Vec<String>),
    Failed(Vec<String>),
    TimedOut(Vec<String>),
}

pub(super) fn judge_run(run: &mut Run, result: Checks) -> Judged {
    match result {
        Checks::Pending => Judged::Pending,
        Checks::Green if run.rerun => Judged::Flake,
        Checks::Green => Judged::Green,
        Checks::Failed(names) if run.rerun => Judged::Failed(names),
        Checks::Failed(names) => {
            run.rerun = true;
            run.retried = names.clone();
            Judged::Rerun(names)
        }
        Checks::TimedOut(names) => Judged::TimedOut(names),
    }
}

pub(super) fn retried(mut run: Run, names: Vec<String>) -> Run {
    run.rerun = true;
    run.retried = names;
    run
}

pub(super) fn idle(why: &str) -> Vec<Command> {
    vec![Command::Idle {
        why: why.to_string(),
    }]
}

impl State {
    pub fn new(cfg: &Train) -> State {
        State {
            next: 1,
            sizing: Sizing::start(cfg),
            phase: Phase::Idle,
            ejected: BTreeMap::new(),
            holds: Holds::default(),
            priority: BTreeSet::new(),
            flakes_in_row: 0,
            failures_in_row: 0,
            landed: 0,
            last: None,
            tip: None,
        }
    }

    pub fn mark_of(&self, sha: &str) -> u64 {
        self.tip
            .as_ref()
            .filter(|tip| tip.sha == sha)
            .map_or(0, |tip| tip.mark)
    }

    pub fn hold_project(&mut self, reason: &str) {
        self.holds.project = Some(reason.to_string());
    }

    pub fn hold_pr(&mut self, number: u64, reason: &str) {
        self.holds.prs.insert(number, reason.to_string());
    }

    pub fn resume_project(&mut self) {
        self.holds.project = None;
        self.failures_in_row = 0;
        self.flakes_in_row = 0;
    }

    pub fn resume_pr(&mut self, number: u64) {
        self.holds.prs.remove(&number);
    }

    pub fn position(&self) -> &'static str {
        match self.phase {
            Phase::Idle => "idle",
            Phase::Building { .. } => "building",
            Phase::Testing(_) => "testing",
            Phase::Diagnosing(_) => "diagnosing",
            Phase::Bisecting(_) => "bisecting",
            Phase::Landing(_) => "landing",
        }
    }

    pub fn advance(&mut self, cfg: &Train, obs: Observation) -> Vec<Command> {
        let phase = std::mem::replace(&mut self.phase, Phase::Idle);
        match (phase, obs) {
            (Phase::Idle, Observation::Ready { main, pulls, .. }) => {
                self.on_ready(cfg, main, &pulls)
            }
            (
                Phase::Building { n, base, members },
                Observation::Built {
                    sha,
                    included,
                    ejected,
                    now,
                },
            ) => {
                let run = Run {
                    n,
                    base,
                    members,
                    candidate: sha,
                    pushed_at: now,
                    retried: Vec::new(),
                    rerun: false,
                };
                self.on_built(run, &included, &ejected)
            }
            (Phase::Building { .. }, Observation::BuildFailed { reason }) => {
                self.note_failure();
                idle(&reason)
            }
            (Phase::Testing(run), Observation::Checks { result, .. }) => {
                self.on_testing(run, result)
            }
            (Phase::Testing(run), Observation::Retried { names, result }) => {
                self.on_testing(retried(run, names), result)
            }
            (Phase::Diagnosing(_), Observation::Diagnosed { flaky }) => self.on_diagnosed(flaky),
            (Phase::Bisecting(bisect), obs) => self.on_bisect(bisect, obs),
            (Phase::Landing(landing), Observation::Landed) => self.on_landed(cfg, landing),
            (Phase::Landing(mut landing), Observation::Waits { now }) => {
                if landing.waited == 0 {
                    landing.waited = now;
                }
                self.phase = Phase::Landing(landing);
                vec![Command::Wait]
            }
            (Phase::Landing(mut landing), Observation::Cleared(ground)) => {
                landing.ground = Some(ground);
                let cmd = Command::Land {
                    base: landing.base.clone(),
                    sha: landing.sha.clone(),
                    members: landing.members.clone(),
                };
                self.phase = Phase::Landing(landing);
                vec![cmd]
            }
            (Phase::Landing(_), Observation::MainMoved) => {
                self.last = Some("main moved".to_string());
                idle("main moved")
            }
            (Phase::Landing(_), Observation::NotAllowed { reason }) => {
                self.last = Some(reason.clone());
                idle(&reason)
            }
            (Phase::Landing(landing), Observation::Refused { refusals }) => {
                self.on_refused(landing, &refusals)
            }
            (phase, _) => {
                self.phase = phase;
                vec![Command::Wait]
            }
        }
    }

    pub(super) fn take_number(&mut self) -> u64 {
        let n = self.next.max(1);
        self.next = n.saturating_add(1);
        n
    }

    pub fn blocked(&self, members: &[Member]) -> bool {
        let through = matches!(members, [only] if self.holds.passes(only.number));
        (self.holds.project.is_some() && !through)
            || members
                .iter()
                .any(|m| self.holds.prs.contains_key(&m.number))
    }

    pub(super) fn note_failure(&mut self) {
        self.failures_in_row += 1;
        if self.failures_in_row >= FAILURES_TO_HOLD && self.holds.project.is_none() {
            self.holds.project = Some("three builds failed in a row".to_string());
        }
    }

    pub(super) fn record_ejects(&mut self, list: &[Eject]) -> Vec<Command> {
        if list.is_empty() {
            return Vec::new();
        }
        for e in list {
            self.ejected.insert(e.number, e.head.clone());
        }
        self.sizing.ejected();
        list.iter().cloned().map(Command::Eject).collect()
    }

    pub(super) fn flake(&mut self, run: Run) -> Vec<Command> {
        self.flakes_in_row += 1;
        let cmd = Command::Diagnose {
            sha: run.candidate.clone(),
            names: run.retried.clone(),
        };
        self.phase = Phase::Diagnosing(run);
        vec![cmd]
    }

    pub(super) fn timed_out(&mut self, names: &[String]) -> Vec<Command> {
        self.sizing.failed();
        self.note_failure();
        let why = format!("timed out: {}", names.join(", "));
        self.last = Some(why.clone());
        vec![Command::Idle { why }]
    }

    fn on_ready(&mut self, cfg: &Train, main: String, pulls: &[ReadyPull]) -> Vec<Command> {
        let line = queue(pulls, &self.holds, &self.ejected, &self.priority);
        let members = select(&line, self.sizing.effective(cfg));
        if let Some(reason) = &self.holds.project {
            if members.is_empty() {
                return idle(&format!("held: {reason}"));
            }
        }
        if members.is_empty() {
            return idle("nothing ready");
        }
        let n = self.take_number();
        self.phase = Phase::Building {
            n,
            base: main.clone(),
            members: members.clone(),
        };
        vec![Command::Build {
            n,
            base: main,
            members,
        }]
    }

    fn on_built(&mut self, run: Run, included: &[u64], ejected: &[Eject]) -> Vec<Command> {
        let mut cmds = self.record_ejects(ejected);
        let members: Vec<Member> = run
            .members
            .iter()
            .filter(|m| included.contains(&m.number))
            .cloned()
            .collect();
        if members.is_empty() || run.candidate.is_empty() {
            if cmds.is_empty() {
                cmds.extend(idle("nothing built"));
            }
            return cmds;
        }
        self.phase = Phase::Testing(Run { members, ..run });
        cmds.push(Command::Wait);
        cmds
    }

    fn on_testing(&mut self, mut run: Run, result: Checks) -> Vec<Command> {
        match judge_run(&mut run, result) {
            Judged::Pending => {
                self.phase = Phase::Testing(run);
                vec![Command::Wait]
            }
            Judged::Green => self.try_land(run),
            Judged::Flake => self.flake(run),
            Judged::Rerun(names) => {
                let cmd = Command::Rerun {
                    sha: run.candidate.clone(),
                    names,
                };
                self.phase = Phase::Testing(run);
                vec![cmd]
            }
            Judged::Failed(names) => self.real_failure(run, &names),
            Judged::TimedOut(names) => self.timed_out(&names),
        }
    }

    fn try_land(&mut self, run: Run) -> Vec<Command> {
        if self.blocked(&run.members) {
            return idle("held");
        }
        let cmd = Command::Land {
            base: run.base.clone(),
            sha: run.candidate.clone(),
            members: run.members.clone(),
        };
        self.phase = Phase::Landing(Landing {
            base: run.base,
            sha: run.candidate,
            members: run.members,
            then: Vec::new(),
            bisected: false,
            waited: 0,
            ground: None,
        });
        vec![cmd]
    }

    fn real_failure(&mut self, run: Run, names: &[String]) -> Vec<Command> {
        if run.members.len() > 1 {
            return self.start_bisect(run.base, run.members, names.to_vec());
        }
        let Some(only) = run.members.first() else {
            return idle("empty batch");
        };
        let eject = Eject {
            number: only.number,
            head: only.head.clone(),
            reason: format!("failed {} twice", names.join(", ")),
        };
        self.failures_in_row = 0;
        self.last = Some(format!("#{} failed twice", only.number));
        self.record_ejects(&[eject])
    }

    fn on_landed(&mut self, cfg: &Train, landing: Landing) -> Vec<Command> {
        for m in &landing.members {
            self.ejected.remove(&m.number);
            self.priority.remove(&m.number);
        }
        let mut cmds = self.record_ejects(&landing.then);
        if !landing.bisected {
            self.sizing.landed_clean(cfg);
        }
        self.landed += landing.members.len() as u64;
        self.failures_in_row = 0;
        self.flakes_in_row = 0;
        let list: Vec<String> = landing
            .members
            .iter()
            .map(|m| format!("#{}", m.number))
            .collect();
        let short: String = landing.sha.chars().take(7).collect();
        self.last = Some(format!("landed {} at {short}", list.join(" ")));
        self.tip = landing.ground.map(|ground| Tip {
            sha: landing.sha,
            mark: ground.mark,
        });
        cmds.extend(idle("landed"));
        cmds
    }

    fn on_refused(&mut self, landing: Landing, refusals: &[Refusal]) -> Vec<Command> {
        let list: Vec<Eject> = refusals.iter().map(|r| r.eject.clone()).collect();
        let mut cmds = self.record_ejects(&list);
        for r in refusals.iter().filter(|r| r.approval) {
            self.ejected.remove(&r.eject.number);
        }
        cmds.extend(self.record_ejects(&landing.then));
        let why: Vec<String> = list
            .iter()
            .map(|e| format!("#{}: {}", e.number, e.reason))
            .collect();
        let note = format!("not landed, {}", why.join("; "));
        self.last = Some(note.clone());
        cmds.extend(idle(&note));
        cmds
    }

    fn on_diagnosed(&mut self, flaky: Vec<Flaky>) -> Vec<Command> {
        if self.flakes_in_row >= FLAKES_TO_HOLD && self.holds.project.is_none() {
            self.holds.project = Some("flaky tests three cycles in a row".to_string());
        }
        if flaky.is_empty() {
            self.last = Some("flake, test unknown".to_string());
            return idle("flake, test unknown");
        }
        let tests: Vec<&str> = flaky.iter().map(|f| f.test.as_str()).collect();
        self.last = Some(format!("flaky: {}", tests.join(", ")));
        vec![Command::Quarantine { flaky }]
    }
}
