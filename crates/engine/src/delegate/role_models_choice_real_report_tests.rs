use super::run::Missing;
use super::*;
use crate::delegate::choice::replay::{Due, Plan, Replayed, Score};

const TOOLS: [Tool; 3] = [Tool::Claude, Tool::Codex, Tool::Agy];

pub(super) struct Side {
    score: Score,
    work: f64,
    seats: Vec<(String, String)>,
}

impl Side {
    pub fn of(replayed: &Replayed, plans: &[Plan], due: &[Due]) -> Side {
        let finished = || replayed.finished.iter();
        Side {
            score: replayed.score,
            work: finished().map(|one| due[one.due].work).sum(),
            seats: finished()
                .map(|one| {
                    let seat = &plans[one.seat].seat;
                    (seat.tool.clone(), seat.key.clone())
                })
                .collect(),
        }
    }

    fn of_tool(&self, tool: Tool) -> usize {
        self.seats.iter().filter(|(of, _)| of == tool.raw()).count()
    }

    fn of_account(&self, tool: Tool, account: &str) -> usize {
        let own = |(of, key): &&(String, String)| of == tool.raw() && key == account;
        self.seats.iter().filter(own).count()
    }
}

pub(super) struct Report<'a> {
    pub days: f64,
    pub before: f64,
    pub without_plan: usize,
    pub unread: bool,
    pub asked: &'a [Asked],
    pub accounts: &'a [(Tool, String)],
    pub plans: &'a [Plan],
    pub sizes: &'a Sizes,
    pub missing: &'a Missing,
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
            let Found {
                worked_out,
                median,
                plain,
            } = found;
            format!("worked out {worked_out}, median of the tool {median}, assumed {plain}")
        };
        let reviews = self.really(|one| one.due.maker.is_some());
        let mut lines = vec![
            format!("days: {}, jobs: {}", self.days, self.asked.len()),
            format!("jobs of a tool without a plan, left out: {}", self.without_plan),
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
            format!("chat without an account, left out: {:.2}", self.missing.chat),
            format!("calls without a price, left out: {}", self.missing.unpriced),
            "both choices: the role picks, tools and accounts of today's settings".to_string(),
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
        let reviews = self.really(|one| one.due.maker.is_some());
        let other = |one: &Asked| one.due.maker.as_ref().is_some_and(|by| *by != one.maker);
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
            row("work done", money(|side| side.work)),
        ];
        let sides = |really: usize, of: &dyn Fn(&Side) -> usize| {
            [really, of(&self.old), of(&self.new)].map(|count| count.to_string())
        };
        for tool in TOOLS {
            let really = self.really(|one| one.tool == tool);
            lines.push(row(tool.raw(), sides(really, &|side| side.of_tool(tool))));
        }
        for (at, (tool, account)) in self.accounts.iter().enumerate() {
            let really = self.really(|one| one.tool == *tool && one.account == *account);
            let name = format!("account {} ({})", at + 1, tool.raw());
            let of = |side: &Side| side.of_account(*tool, account);
            lines.push(row(&name, sides(really, &of)));
        }
        let unnamed = self.really(|one| one.account.is_empty());
        lines.push(row(
            "account not recorded",
            [unnamed.to_string(), none(), none()],
        ));
        lines
    }

    pub fn text(&self) -> String {
        let really = TOOLS.map(|tool| self.really(|one| one.tool == tool));
        let old = TOOLS.map(|tool| self.old.of_tool(tool));
        let limits: u32 = self.asked.iter().map(|one| one.limits).sum();
        let near = format!(
            "the old choice's replay and what happened: {:.0} % of the jobs on the same tool, limits met by jobs {} and {limits}",
            same_tool(&really, &old),
            self.old.score.limits_met_by_jobs,
        );
        let amounts = "amounts are dollars at API prices; a job weighs the same on every model, so its cost elsewhere isn't known";
        let mut lines = self.about();
        lines.push(String::new());
        lines.extend(self.table());
        lines.push(String::new());
        lines.extend([near, amounts.to_string()]);
        lines.join("\n")
    }
}

#[test]
fn the_share_on_the_same_tool_compares_parts_not_counts() {
    assert_eq!(same_tool(&[10, 10, 0], &[5, 5, 0]), 100.0);
    assert_eq!(same_tool(&[10, 0, 0], &[5, 5, 0]), 50.0);
    assert_eq!(same_tool(&[0, 0, 3], &[0, 0, 0]), 0.0);
}
