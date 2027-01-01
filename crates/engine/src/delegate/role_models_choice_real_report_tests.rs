use super::jobs::{ByTool, Left, Stay};
use super::run::Unpriced;
use super::*;
use crate::delegate::choice::replay::{Due, Plan, Replayed, Score};

const TOOLS: [Tool; 3] = [Tool::Claude, Tool::Codex, Tool::Agy];
const LEAST_FINISHED: f64 = 90.0;
const LEAST_ON_THE_SAME_TOOL: f64 = 70.0;

pub(super) struct Side {
    score: Score,
    work: f64,
    jobs: Vec<usize>,
    seats: Vec<(String, String)>,
    waits: Vec<String>,
}

impl Side {
    pub fn of(replayed: &Replayed, plans: &[Plan], due: &[Due]) -> Side {
        let finished = || replayed.finished.iter();
        Side {
            score: replayed.score,
            work: finished().map(|one| due[one.due].work).sum(),
            jobs: finished().map(|one| one.due).collect(),
            seats: finished()
                .map(|one| {
                    let seat = &plans[one.seat].seat;
                    (seat.tool.clone(), seat.key.clone())
                })
                .collect(),
            waits: waits::of(replayed, plans, due),
        }
    }

    fn of_tool(&self, tool: Tool) -> usize {
        self.seats.iter().filter(|(of, _)| of == tool.raw()).count()
    }

    fn tools(&self, jobs: usize) -> Vec<Option<&str>> {
        let mut all = vec![None; jobs];
        for (job, (tool, _)) in self.jobs.iter().zip(&self.seats) {
            all[*job] = Some(tool.as_str());
        }
        all
    }

    fn of_account(&self, tool: Tool, account: &str) -> usize {
        let own = |(of, key): &&(String, String)| of == tool.raw() && key == account;
        self.seats.iter().filter(own).count()
    }
}

pub(super) struct Report<'a> {
    pub days: f64,
    pub before: f64,
    pub log_days: f64,
    pub log_age: f64,
    pub days_open: &'a [(&'a str, f64)],
    pub left: &'a Left,
    pub unread: bool,
    pub asked: &'a [Asked],
    pub accounts: &'a [(Tool, String)],
    pub plans: &'a [Plan],
    pub sizes: &'a Sizes,
    pub chat_unplaced: f64,
    pub unpriced: &'a Unpriced,
    pub old: Side,
    pub new: Side,
}

fn same_tool(really: &[usize], replayed: &[usize]) -> f64 {
    let whole = |all: &[usize]| all.iter().sum::<usize>().max(1) as f64;
    let (a, b) = (whole(really), whole(replayed));
    let pairs = really.iter().zip(replayed);
    100.0
        * pairs
            .map(|(x, y)| (*x as f64 / a).min(*y as f64 / b))
            .sum::<f64>()
}

fn by_tool(counts: &ByTool) -> String {
    let all = TOOLS.iter().map(|tool| {
        let count = counts.get(tool.raw()).copied().unwrap_or_default();
        format!("{} {count}", tool.raw())
    });
    all.collect::<Vec<String>>().join(", ")
}

fn trust(really: &[(Tool, bool)], old: &[Option<&str>]) -> String {
    let well = || really.iter().zip(old).filter(|((_, well), _)| *well);
    let done = || well().filter(|(_, by)| by.is_some());
    let same = done().filter(|((tool, _), by)| **by == Some(tool.raw()));
    if well().count() == 0 {
        return "can't be trusted: no job really finished in these days".to_string();
    }
    let percent = |part: usize, whole: usize| 100.0 * part as f64 / whole.max(1) as f64;
    let same = percent(same.count(), done().count());
    let done = percent(done().count(), well().count());
    let word = match done >= LEAST_FINISHED && same >= LEAST_ON_THE_SAME_TOOL {
        true => "can",
        false => "can't",
    };
    let shown = |percent: f64| (percent * 10.0).floor() / 10.0;
    format!(
        "{word} be trusted: the old choice's replay finished {:.1} % of the jobs that really finished (needs {LEAST_FINISHED} %), and did {:.1} % of those on the same tool (needs {LEAST_ON_THE_SAME_TOOL} %)",
        shown(done),
        shown(same),
    )
}

fn side_by_side(asked: &[Asked]) -> usize {
    let times = asked.iter().flat_map(|one| {
        let unknown = one.stays.iter().all(|stay| stay.ended <= stay.began);
        let ended = move |stay: &Stay| match unknown {
            true => stay.began + one.due.takes,
            false => stay.ended,
        };
        one.stays.iter().map(move |stay| (stay.began, ended(stay)))
    });
    let mut turns: Vec<(f64, bool)> = times
        .filter(|(began, ended)| ended > began)
        .flat_map(|(began, ended)| [(began, true), (ended, false)])
        .collect();
    turns.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
    let (mut running, mut most) = (0, 0);
    for (_, began) in turns {
        running = if began { running + 1 } else { running - 1 };
        most = running.max(most);
    }
    most
}

impl Report<'_> {
    fn really(&self, wanted: impl Fn(&Asked) -> bool) -> usize {
        self.asked.iter().filter(|one| wanted(one)).count()
    }

    fn has_plan(&self, (tool, account): &(Tool, String)) -> bool {
        let mut seats = self.plans.iter().map(|plan| &plan.seat);
        seats.any(|seat| seat.tool == tool.raw() && seat.key == *account)
    }

    fn about(&self) -> Vec<String> {
        let found = |found: &Found| {
            format!(
                "one reading {}, rise between readings {}, no such limit {}, median of the tool {}, assumed {}; raised to the most work really done {}",
                found.reading, found.rise, found.endless, found.median, found.plain, found.raised
            )
        };
        let (left, unpriced) = (self.left, self.unpriced);
        let unnamed = &left.unnamed;
        let open = self.days_open.iter();
        let open: Vec<String> = open
            .map(|(tool, days)| format!("{tool} {days:.1}"))
            .collect();
        let reviews = self.really(|one| one.due.maker.is_some());
        let mut lines = vec![
            format!("days: {}, jobs: {}", self.days, self.asked.len()),
            format!("jobs of a tool without a plan, left out: {}", left.without_plan),
            format!("jobs refused before they started, left out: {}", left.refused),
            format!("jobs sent to another machine, left out: {}", left.elsewhere),
            format!("jobs whose record names no account: {}", by_tool(&unnamed.tools)),
            format!(
                "of these: refused {}, sent to another machine {}, placed on the login in use then {}, can't be placed and left out {} (known work {:.2})",
                unnamed.refused, unnamed.elsewhere, unnamed.in_use, unnamed.unplaced, unnamed.work
            ),
            format!(
                "runs that were tried again, left out: {} (known work {:.2})",
                left.again, left.again_work
            ),
            format!(
                "work not known: {} (they get the usual amount)",
                self.really(|one| !one.known)
            ),
            format!(
                "reviews: {reviews}, writer named by a record: {} (the others count as the chat tool's)",
                self.really(|one| one.writer)
            ),
            format!("accounts: {}, plans: {}", self.accounts.len(), self.plans.len()),
            format!(
                "accounts without a plan, their tool isn't allowed today: {}",
                self.accounts.iter().filter(|own| !self.has_plan(own)).count()
            ),
            format!("size of a session: {}", found(&self.sizes.session)),
            format!("size of a week: {}", found(&self.sizes.week)),
            format!("plans whose weekly reset isn't known: {}", self.sizes.resets_unknown),
            format!(
                "the log of jobs and calls goes back {:.1} days and was read up to {:.1} hours ago",
                self.log_days, self.log_age
            ),
            "a size counts the work the replay spends: each job as it is replayed, and the same chat; what is left out is in neither".to_string(),
            format!("chat without an account, left out: {:.2}", self.chat_unplaced),
            format!("calls that came without a price: {}", by_tool(&unpriced.came)),
            format!(
                "of these, priced now from their tokens and today's price list: {}",
                by_tool(&unpriced.priced)
            ),
            format!(
                "of these, in jobs whose cost the tool told: {}",
                by_tool(&unpriced.said)
            ),
            format!(
                "of these, still without a price, left out: {} (no model named: {})",
                by_tool(&unpriced.left),
                unpriced.unnamed
            ),
            format!(
                "failed jobs whose record doesn't say if a limit stopped them: {}",
                left.unsaid
            ),
            "both choices: the role picks, tools and accounts of today's settings".to_string(),
            "both choices: a tool whose jobs take no account offers only its login in use, and a limit that was met closes the account until that window resets".to_string(),
            "the login in use is the one the tool's own log names; where it names none, the one that did the most jobs that day, but for claude none".to_string(),
            format!(
                "days on which the log names no login in use, so none counts as it: {}",
                open.join(", ")
            ),
            "an agy login that isn't in use runs one job at a time, in both choices".to_string(),
            "neither choice has a limit of its own for jobs at a time; the limits of each account stay".to_string(),
            "the replays go in steps of 10 minutes, so a short job runs beside more others there than it really did".to_string(),
            "a delegated job is never held back: Notchling refuses it and says when to ask again; the replays count a job as refused when its first ask was".to_string(),
            "a refused job asks again every 10 minutes, with the new choice at the time it was told, and passes back the time of its first ask: five hours after it the job is urgent".to_string(),
            "really counts only jobs that finished, and a refused job once; the refused ones are a lower bound: a job refused before it has a record leaves no trace".to_string(),
            format!(
                "the new choice learns each hour from what had ended by then; days of records before the first day: {:.1}",
                self.before
            ),
        ];
        if self.unread {
            lines.push("some records can't be read".to_string());
        }
        lines
    }

    fn table(&self) -> Vec<String> {
        let row = |name: &str, [really, old, new]: [String; 3]| {
            format!("{name:<34}{really:>10}{old:>10}{new:>10}")
        };
        let none = || "-".to_string();
        let money = |of: fn(&Side) -> f64| {
            [
                none(),
                format!("{:.2}", of(&self.old)),
                format!("{:.2}", of(&self.new)),
            ]
        };
        let count = |really: Option<usize>, of: fn(&Score) -> u32| {
            let really = really.map_or_else(none, |count| count.to_string());
            let told = |side: &Side| of(&side.score).to_string();
            [really, told(&self.old), told(&self.new)]
        };
        let limits = self.asked.iter().map(|one| one.limits as usize).sum();
        let reviews = self.really(|one| one.well && one.due.maker.is_some());
        let other = |one: &Asked| {
            let maker = one.due.maker.as_ref();
            one.well && maker.is_some_and(|by| *by != one.maker)
        };
        let mut refused = count(None, |score| score.refused);
        refused[0] = format!(">={}", self.really(|one| one.refused));
        let well = self.really(|one| one.well);
        let mut lines = vec![
            row("", ["really", "old", "new"].map(str::to_string)),
            row("room lost at weekly resets", money(|side| side.score.lost)),
            row(
                "limits met, chat too",
                count(None, |score| score.limits_met),
            ),
            row(
                "limits met by jobs",
                count(Some(limits), |score| score.limits_met_by_jobs),
            ),
            row("refused before they started", refused),
            row("reviews", count(Some(reviews), |score| score.reviews)),
            row(
                "reviews by another maker",
                count(Some(self.really(other)), |score| score.reviews_elsewhere),
            ),
            row("jobs done", count(Some(well), |score| score.done)),
            row(
                "jobs left open",
                count(Some(self.asked.len() - well), |score| score.open),
            ),
            row(
                "most jobs side by side",
                count(Some(side_by_side(self.asked)), |score| score.side_by_side),
            ),
            row("work done", money(|side| side.work)),
        ];
        let sides = |really: usize, of: &dyn Fn(&Side) -> usize| {
            [really, of(&self.old), of(&self.new)].map(|count| count.to_string())
        };
        for tool in TOOLS {
            let really = self.really(|one| one.well && one.tool == tool);
            lines.push(row(tool.raw(), sides(really, &|side| side.of_tool(tool))));
        }
        for (at, (tool, account)) in self.accounts.iter().enumerate() {
            let own = |one: &Asked| one.tool == *tool && one.account == *account;
            let really = self.really(|one| one.well && own(one));
            let name = format!("account {} ({})", at + 1, tool.raw());
            let of = |side: &Side| side.of_account(*tool, account);
            lines.push(row(&name, sides(really, &of)));
        }
        lines
    }

    pub fn text(&self) -> String {
        let really = TOOLS.map(|tool| self.really(|one| one.well && one.tool == tool));
        let old = TOOLS.map(|tool| self.old.of_tool(tool));
        let limits: u32 = self.asked.iter().map(|one| one.limits).sum();
        let near = format!(
            "the old choice's replay and what happened: the tools' shares of the jobs overlap by {:.0} %, limits met by jobs {} and {limits}",
            same_tool(&really, &old),
            self.old.score.limits_met_by_jobs,
        );
        let amounts = "amounts are dollars at API prices; a job weighs the same on every model, so its cost elsewhere isn't known";
        let mut lines = self.about();
        lines.push(String::new());
        lines.extend(self.table());
        for (name, side) in [("old", &self.old), ("new", &self.new)] {
            lines.push(String::new());
            lines.push(format!("how long the jobs waited, {name} choice, in hours (the median is of those that waited; an open job counts up to the end)"));
            lines.extend(side.waits.iter().cloned());
        }
        lines.push(String::new());
        let jobs = self.asked.iter().map(|one| (one.tool, one.well));
        let jobs: Vec<(Tool, bool)> = jobs.collect();
        let trust = trust(&jobs, &self.old.tools(jobs.len()));
        lines.extend([near, amounts.to_string(), trust]);
        lines.join("\n")
    }
}

#[test]
fn a_replay_is_trusted_when_it_does_the_real_jobs_on_the_real_tools() {
    let mut really = vec![(Tool::Claude, true); 10];
    really.push((Tool::Claude, false));
    let (same, other) = (Some(Tool::Claude.raw()), Some(Tool::Codex.raw()));
    let told = |on_same: usize, on_other: usize, open: usize| {
        let mut old = vec![same; on_same];
        old.extend(vec![other; on_other]);
        old.extend(vec![None; open]);
        old.push(same);
        assert_eq!(old.len(), really.len());
        trust(&really, &old)
    };
    let good = told(7, 2, 1);
    assert!(good.starts_with("can be trusted: "), "{good}");
    assert!(good.contains("90.0 %") && good.contains("77.7 %"), "{good}");
    let few = told(8, 0, 2);
    assert!(few.starts_with("can't be trusted: "), "{few}");
    assert!(few.contains("80.0 %") && few.contains("100.0 %"), "{few}");
    let elsewhere = told(6, 4, 0);
    assert!(elsewhere.starts_with("can't be trusted: "), "{elsewhere}");
    assert!(elsewhere.contains("60.0 %"), "{elsewhere}");
    let none = trust(&[(Tool::Claude, false)], &[same]);
    assert!(none.starts_with("can't be trusted: "), "{none}");
}

#[test]
fn the_really_column_counts_finished_jobs_and_each_refused_job_once() {
    let at = |hours: f64| START + hours * HOUR;
    let review = |tool: &str, model: &str, hours: f64, end: record::End| {
        let mut one = done(tool, model, at(hours), 10.0);
        (one.write, one.outcome) = (false, Some(end));
        one
    };
    let refusal = |hours: f64| {
        let mut one = done("codex", "gpt-6-sol", at(hours), 0.1);
        (one.session, one.outcome) = (None, Some(record::End::Failed));
        one.description = PROMPT.into();
        one
    };
    let mut ran = done("codex", "gpt-6-sol", at(3.0), 10.0);
    ran.description = PROMPT.into();
    let case = Case::of(vec![
        refusal(1.0),
        refusal(1.5),
        refusal(2.0),
        ran,
        review("codex", "gpt-6-sol", 4.0, record::End::Ok),
        review("codex", "gpt-6-sol", 5.0, record::End::Failed),
        review("claude", "opus", 6.0, record::End::Ok),
    ]);
    let asked = case.asked();
    assert_eq!(asked.len(), 4);
    let side = || Side {
        score: Score::default(),
        work: 0.0,
        jobs: Vec::new(),
        seats: Vec::new(),
        waits: Vec::new(),
    };
    let report = Report {
        days: 14.0,
        before: 0.0,
        log_days: 0.0,
        log_age: 0.0,
        days_open: &[],
        left: &Left::default(),
        unread: false,
        asked: &asked,
        accounts: &[(Tool::Codex, "one".to_string())],
        plans: &[],
        sizes: &Sizes::default(),
        chat_unplaced: 0.0,
        unpriced: &Unpriced::default(),
        old: side(),
        new: side(),
    };
    let table = report.table();
    for (name, count) in [
        ("refused before they started", ">=1"),
        ("reviews", "2"),
        ("reviews by another maker", "1"),
        ("jobs done", "3"),
        ("jobs left open", "1"),
        ("most jobs side by side", "1"),
        ("codex", "2"),
        ("account 1 (codex)", "2"),
    ] {
        let cells = format!("{name:<34}{count:>10}");
        let told = table.iter().any(|line| line.starts_with(&cells));
        assert!(told, "{cells} in {table:#?}");
    }
    let about = report.about();
    let bound = about.iter().any(|line| line.contains("a lower bound"));
    assert!(bound, "{about:#?}");
}

#[test]
fn jobs_are_side_by_side_while_both_run() {
    let ran = |hours: f64| done("claude", "opus", START + hours * HOUR, 30.0);
    let most = |jobs: Vec<Delegation>| side_by_side(&Case::of(jobs).asked());
    assert_eq!(most(Vec::new()), 0);
    assert_eq!(most(vec![ran(1.0), ran(1.5)]), 1, "one begins as one ends");
    assert_eq!(most(vec![ran(1.0), ran(1.25), ran(1.5)]), 2);
    let mut open = ran(1.0);
    (open.ended, open.outcome) = (None, None);
    let usual = "a job without an end runs as long as the others";
    assert_eq!(most(vec![open.clone(), ran(9.0)]), 1, "{usual}");
    assert_eq!(most(vec![open, ran(1.25)]), 2, "{usual}");
}

#[test]
fn the_share_on_the_same_tool_compares_parts_not_counts() {
    assert_eq!(same_tool(&[10, 10, 0], &[5, 5, 0]), 100.0);
    assert_eq!(same_tool(&[10, 0, 0], &[5, 5, 0]), 50.0);
    assert_eq!(same_tool(&[0, 0, 3], &[0, 0, 0]), 0.0);
}
