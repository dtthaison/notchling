use super::*;
use crate::delegate::choice::Seen;
use crate::delegate::pool::{Asker, Ranking};
use crate::delegate::real;

const CLAIM: &str = "claim";
const CODE: &str = "code";
const READ: &str = "read";

pub struct Claim<'a> {
    pub catalog_file: &'a Path,
    pub write: bool,
    pub urgent: bool,
    pub chat: Option<Tool>,
    pub others: Vec<(Tool, Vec<PoolAccount>)>,
}

impl Claim<'_> {
    fn role(&self, model: &str, deps: &Deps) -> &'static str {
        let reviews = |(own, _): &(String, String)| claude_reviews::wrote(model, own);
        match self.write {
            true => CODE,
            false if model.is_empty() => READ,
            false if claude_reviews::reviewers(REVIEW, deps).iter().any(reviews) => REVIEW,
            false => READ,
        }
    }

    fn lives(&self, tool: Tool, accounts: &[PoolAccount], caller: Option<&str>) -> Lives {
        let mut rows = accounts.to_vec();
        for row in &mut rows {
            row.asking |= caller == Some(row.id.as_str());
        }
        let mut pools = self.others.clone();
        pools.retain(|(other, _)| *other != tool);
        pools.push((tool, rows));
        Lives {
            as_marked: true,
            quotas: pools.iter().map(|(tool, _)| (*tool, None)).collect(),
            pools,
            ..Lives::default()
        }
    }

    pub fn rank(
        &self,
        tool: Tool,
        accounts: &[PoolAccount],
        asker: Asker<'_>,
        now: f64,
    ) -> Ranking {
        let mut deps = real::deps_to_choose(self.catalog_file);
        deps.caller_tool = self.chat;
        let roles = Roles::load(deps.catalog_file.as_deref());
        let mut lives = self.lives(tool, accounts, asker.caller);
        let none = |of: Tool| {
            lives
                .pools
                .iter()
                .all(|(own, rows)| *own != of || rows.is_empty())
        };
        lives.off = switches::off_tools(&deps);
        lives.off.extend(
            [Tool::Codex, Tool::Agy, Tool::Claude]
                .into_iter()
                .filter(|of| none(*of)),
        );
        lives.off.retain(|off| *off != tool);
        let role = self.role(asker.model, &deps);
        let claimed = Some((tool, asker.model, CLAIM));
        let table = Table::with(role, &roles, &deps, &mut lives, now, claimed);
        let base = Job {
            role: role.to_string(),
            special: special(role),
            urgent: self.urgent,
            known_only: asker.caps.strict,
            ..Job::default()
        };
        let job = Job {
            role: CLAIM.to_string(),
            ..table.learned.job(base, &table.places)
        };
        let chosen = choice::choose(&job, &table.places, Host::default(), now);
        let seen = |wanted: fn(&Seen) -> bool| chosen.looked.iter().any(|one| wanted(&one.seen));
        let mut ranking = Ranking {
            best: None,
            next_reset: None,
            capped: seen(|seen| matches!(seen, Seen::Busy | Seen::Crowded)),
            only_off: !seen(|seen| *seen != Seen::Off) && !accounts.is_empty(),
        };
        match chosen.decision {
            Decision::Take { seat, offer, why } => {
                ranking.best = table.seat((seat, offer), why, now);
            }
            Decision::Wait(Wait::Reset(at)) => ranking.next_reset = Some(at),
            _ => {}
        }
        ranking
    }
}

#[cfg(test)]
#[path = "role_models_choice_claim_tests.rs"]
mod tests;
