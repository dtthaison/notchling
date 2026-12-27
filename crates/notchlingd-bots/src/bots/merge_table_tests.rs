use super::*;
use RunState::{Failed, Passed, Pending};

const TEN: i64 = 600_000;
const HOUR: i64 = 3_600_000;

fn list(names: &[&str], complete: bool) -> Required {
    Required {
        names: names.iter().map(|name| name.to_string()).collect(),
        complete,
    }
}

fn ran(reported: &[(&str, RunState)]) -> Reports {
    reported
        .iter()
        .map(|(name, state)| (name.to_string(), *state))
        .collect()
}

fn summary(runs: Reports, truncated: bool) -> CheckSummary {
    CheckSummary {
        total: runs.len() as u64,
        runs,
        truncated,
        ..Default::default()
    }
}

fn known(runs: &[(&str, RunState)], statuses: &[(&str, RunState)], needs: &[&str]) -> Known {
    let demands = Demands::of(list(needs, true), list(&[], true));
    Known::of(&summary(ran(runs), false), Some(ran(statuses)), &demands)
}

#[test]
fn the_table_one_fact_at_a_time() {
    let unit = ("unit", Passed);
    let demands = |complete| Demands::of(list(&["unit"], true), list(&[], complete));
    let green = || ran(&[unit]);
    let rows = [
        (
            Fact::RedRun,
            known(&[("unit", Failed)], &[], &["unit"]),
            None,
            None,
            [false, false, false],
        ),
        (
            Fact::NeededPending,
            known(&[unit], &[("ci", Pending)], &["unit", "ci"]),
            Some(HOUR),
            Some(Says::NotPassedYet),
            [false, false, false],
        ),
        (
            Fact::OtherPending,
            known(&[unit, ("deploy", Pending)], &[], &["unit"]),
            Some(HOUR),
            Some(Says::NotPassedYet),
            [false, true, true],
        ),
        (
            Fact::RedStatus,
            known(&[unit], &[("ci", Failed)], &["unit", "ci"]),
            Some(0),
            Some(Says::NotPassedYet),
            [false, false, true],
        ),
        (
            Fact::NothingReported,
            known(&[], &[], &[]),
            Some(TEN),
            Some(Says::NoneReported),
            [false, false, true],
        ),
        (
            Fact::NeededSilent,
            known(&[unit], &[], &["unit", "ci"]),
            Some(TEN),
            Some(Says::NotAllReported),
            [false, false, true],
        ),
        (
            Fact::ReportsCut,
            Known::of(
                &summary(green(), true),
                Some(Reports::new()),
                &demands(true),
            ),
            Some(TEN),
            Some(Says::CannotTell),
            [false, false, false],
        ),
        (
            Fact::ListIncomplete,
            Known::of(
                &summary(green(), false),
                Some(Reports::new()),
                &demands(false),
            ),
            Some(TEN),
            Some(Says::CannotTell),
            [false, false, true],
        ),
        (
            Fact::AllPassed,
            known(&[unit], &[], &["unit"]),
            Some(0),
            Some(Says::Passing),
            [true, true, true],
        ),
    ];
    for (fact, known, after, says, [approve_all, plain_after_passing, plain_after_not_yet]) in rows
    {
        assert_eq!(known.facts, vec![fact]);
        for quiet in [0, TEN - 1, TEN, HOUR - 1, HOUR] {
            let got = known.verdict(quiet, &Told::default());
            let due = after.is_some_and(|after| quiet >= after);
            assert_eq!(got.card, says.filter(|_| due), "{fact:?} at {quiet}");
            assert_eq!(got.checks == Checks::Passing, approve_all, "{fact:?}");
            assert_eq!(got.plain.allows(true), plain_after_passing, "{fact:?}");
            assert_eq!(got.plain.allows(false), plain_after_not_yet, "{fact:?}");
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Is {
    NotNeeded,
    Run(RunState),
    Status(RunState),
    Silent,
}

const NEEDED: [Is; 8] = [
    Is::NotNeeded,
    Is::Run(Passed),
    Is::Run(Failed),
    Is::Run(Pending),
    Is::Status(Passed),
    Is::Status(Failed),
    Is::Status(Pending),
    Is::Silent,
];
const MAYBE: [Option<RunState>; 4] = [None, Some(Passed), Some(Failed), Some(Pending)];

#[derive(Clone, Copy, Debug)]
struct Case {
    project: Is,
    github: Is,
    other_run: Option<RunState>,
    other_status: Option<RunState>,
    gate: Option<RunState>,
    listed_whole: bool,
    enforced_whole: bool,
    runs_cut: bool,
    statuses_refused: bool,
}

fn every_case() -> Vec<Case> {
    let mut cases = Vec::new();
    for project in NEEDED {
        for github in NEEDED {
            for other_run in MAYBE {
                for other_status in MAYBE {
                    for bits in 0..32_u8 {
                        let bit = |at: u8| bits & (1 << at) != 0;
                        cases.push(Case {
                            project,
                            github,
                            other_run,
                            other_status,
                            gate: bit(0).then_some(Pending),
                            listed_whole: bit(1),
                            enforced_whole: bit(2),
                            runs_cut: bit(3),
                            statuses_refused: bit(4),
                        });
                    }
                }
            }
        }
    }
    cases
}

struct Expected {
    red: bool,
    pending: Vec<&'static str>,
    needed_pending: bool,
    red_status: bool,
    unsure: bool,
    cut: bool,
    says: Says,
}

impl Case {
    fn needed(&self) -> [(&'static str, Is); 2] {
        [("project", self.project), ("github", self.github)]
    }

    fn read(&self) -> (CheckSummary, Option<Reports>, Demands) {
        let mut runs = Vec::new();
        let mut statuses = Vec::new();
        for (name, is) in self.needed() {
            match is {
                Is::Run(state) => runs.push((name, state)),
                Is::Status(state) => statuses.push((name, state)),
                Is::NotNeeded | Is::Silent => {}
            }
        }
        runs.extend(self.other_run.map(|state| ("other run", state)));
        runs.extend(self.gate.map(|state| (OWN_GATE, state)));
        statuses.extend(self.other_status.map(|state| ("other status", state)));
        let names = |name: &'static str, is: Is| match is {
            Is::NotNeeded => vec![],
            _ => vec![name],
        };
        let demands = Demands::of(
            list(&names("project", self.project), self.listed_whole),
            list(&names("github", self.github), self.enforced_whole),
        );
        let summary = summary(ran(&runs), self.runs_cut);
        let asked = demands.needs_statuses(&summary);
        let statuses = match asked {
            true if self.statuses_refused => None,
            true => Some(ran(&statuses)),
            false => Some(Reports::new()),
        };
        (summary, statuses, demands)
    }

    fn expected(&self) -> Expected {
        let needed = self.needed();
        let is = |wanted: Is| needed.iter().any(|(_, is)| *is == wanted);
        let whole = self.listed_whole && self.enforced_whole;
        let nobody_asks = needed.iter().all(|(_, is)| *is == Is::NotNeeded);
        let every_run_counts = !whole || nobody_asks;
        let red_run = is(Is::Run(Failed)) || (every_run_counts && self.other_run == Some(Failed));
        let refused = self.statuses_refused && !red_run;
        let red_alone = !refused && whole && nobody_asks && self.other_status == Some(Failed);
        let mut pending = Vec::new();
        for (name, is) in needed {
            if is == Is::Run(Pending) || (is == Is::Status(Pending) && !refused) {
                pending.push(name);
            }
        }
        let mut needed_pending = !pending.is_empty();
        if self.other_run == Some(Pending) {
            pending.push("other run");
            needed_pending |= every_run_counts || is(Is::Silent);
        }
        if self.other_status == Some(Pending) && every_run_counts && !refused {
            pending.push("other status");
            needed_pending = true;
        }
        let red_status =
            !refused && (is(Is::Status(Failed)) || (!whole && self.other_status == Some(Failed)));
        let any_run =
            self.other_run.is_some() || needed.iter().any(|(_, i)| matches!(i, Is::Run(_)));
        let any_status = needed.iter().any(|(_, i)| matches!(i, Is::Status(_)))
            || (every_run_counts && self.other_status.is_some());
        let cut = self.runs_cut || refused;
        let nothing = !(any_run || any_status);
        let unsure = cut || !whole || is(Is::Silent) || nothing;
        let says = match () {
            _ if !pending.is_empty() || red_status => Says::NotPassedYet,
            _ if !cut && nothing => Says::NoneReported,
            _ if !cut && is(Is::Silent) => Says::NotAllReported,
            _ if unsure => Says::CannotTell,
            _ => Says::Passing,
        };
        Expected {
            red: red_run || red_alone,
            pending,
            needed_pending,
            red_status,
            unsure,
            cut,
            says,
        }
    }
}

#[test]
fn every_combination_has_one_answer_and_none_goes_silent() {
    let mut passing = 0;
    for case in every_case() {
        let want = case.expected();
        let (summary, statuses, demands) = case.read();
        let known = Known::of(&summary, statuses, &demands);
        let mut pending = known.pending.clone();
        pending.sort();
        let mut wanted_pending = want.pending.clone();
        wanted_pending.sort();
        if !want.red {
            assert_eq!(pending, wanted_pending, "{case:?}");
        }
        let clean = !want.red && want.pending.is_empty() && !want.red_status && !want.unsure;
        let refused = want.red || want.needed_pending || want.cut;
        let sure = !want.red_status && !want.unsure;
        let told = |open: bool, named: bool| Told {
            open,
            named: match named {
                true => known.pending.clone(),
                false => Vec::new(),
            },
        };
        let tolds = [(false, false), (false, true), (true, false), (true, true)];
        for (open, named) in tolds {
            let told = told(open, named);
            let nothing_new = named || want.pending.is_empty();
            let wait = match (open && nothing_new, nothing_new) {
                (true, _) => 0,
                (false, false) => HOUR,
                (false, true) if want.unsure => TEN,
                (false, true) => 0,
            };
            for quiet in [0, TEN - 1, TEN, HOUR - 1, HOUR] {
                let got = known.verdict(quiet, &told);
                let due = !want.red && quiet >= wait;
                let at = (case, quiet, open, named, got);
                let checks = match () {
                    _ if want.red => Checks::Failing,
                    _ if !due => Checks::Running,
                    _ if clean => Checks::Passing,
                    _ if want.says == Says::NoneReported => Checks::Unreported,
                    _ => Checks::Partial,
                };
                assert_eq!(got.card, due.then_some(want.says), "the card: {at:?}");
                assert_eq!(got.checks, checks, "its word: {at:?}");
                if due && !want.pending.is_empty() {
                    assert!(pending.iter().all(|p| known.unmet.contains(p)));
                }
                if got.card == Some(Says::NotPassedYet) {
                    assert!(!known.unmet.is_empty(), "it names something: {at:?}");
                }
                assert_eq!(got.plain == Plain::No, refused, "{at:?}");
                assert_eq!(got.plain == Plain::Yes, !refused && sure, "{at:?}");
            }
        }
        passing += usize::from(clean);
    }
    assert!(passing > 0);
}

#[test]
fn any_change_in_what_reported_starts_the_wait_again() {
    let first = known(&[("unit", Passed)], &[("ci", Pending)], &["unit", "ci"]);
    let same = known(&[("unit", Passed)], &[("ci", Pending)], &["ci", "unit"]);
    let ended = known(&[("unit", Passed)], &[("ci", Passed)], &["unit", "ci"]);
    let quiet = Quiet::from(0).after(&first, 5).after(&same, HOUR);
    assert_eq!(quiet.for_ms(HOUR), HOUR);
    assert_eq!(quiet.after(&ended, HOUR).for_ms(HOUR), 0);
}
