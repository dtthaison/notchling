use super::*;
use crate::delegate::choice::{Closed, Seen};
use crate::delegate::pool::{Asker, Ranking};
use crate::delegate::real;
use crate::delegate::target::{self, Availability};

const CLAIM: &str = "claim";
const READ: &str = "read";

pub struct Claim<'a> {
    pub catalog_file: &'a Path,
    pub role: Option<&'a str>,
    pub write: bool,
    pub urgent: bool,
    pub waiting_since: Option<f64>,
    pub chat: Option<Tool>,
    pub others: Vec<(Tool, Vec<PoolAccount>)>,
}

impl Claim<'_> {
    pub fn counts(tool: Tool, deps: &Deps) -> bool {
        let target = target::of(tool);
        let gone = matches!(target.availability(deps), Availability::NotInstalled(_));
        !gone || target.claims_account() || !live_of(tool, deps).models.is_empty()
    }

    fn role(&self) -> &str {
        match self.role.filter(|role| !role.is_empty()) {
            Some(role) if !self.write || writes(role) => role,
            _ if self.write => CODE,
            _ => READ,
        }
    }

    fn base(&self) -> Job {
        Job {
            urgent: self.urgent,
            waiting_since: self.waiting_since,
            ..Job::default()
        }
    }

    pub fn since(&self, now: f64) -> Option<f64> {
        (!self.urgent).then(|| self.base().since(now))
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
        self.rank_on(None, tool, accounts, asker, now)
    }

    pub fn rank_on(
        &self,
        only: Option<&str>,
        tool: Tool,
        accounts: &[PoolAccount],
        asker: Asker<'_>,
        now: f64,
    ) -> Ranking {
        let mut deps = real::deps_to_choose(self.catalog_file);
        deps.caller_tool = self.chat;
        let roles = Roles::load(deps.catalog_file.as_deref());
        let mut lives = self.lives(tool, accounts, asker.caller);
        let unknown = |of: Tool| lives.pools.iter().all(|(own, _)| *own != of);
        lives.off = switches::off_tools(&deps);
        lives.off.extend(
            [Tool::Codex, Tool::Agy, Tool::Claude]
                .into_iter()
                .filter(|of| unknown(*of)),
        );
        lives.off.retain(|off| *off != tool);
        let role = self.role();
        let claimed = Some((tool, asker.model, CLAIM));
        let mut table = Table::with(role, &roles, &deps, &mut lives, now, claimed);
        for (place, (of, account)) in table.places.iter_mut().zip(&table.accounts) {
            let id = account.as_ref().map(|account| account.id.as_str());
            if *of == tool && only.is_some() && id != only {
                place.closed = Some(Closed::Off);
            }
        }
        let base = Job {
            role: role.to_string(),
            special: special(role),
            known_only: asker.caps.strict,
            ..self.base()
        };
        let job = Job {
            role: CLAIM.to_string(),
            ..table.learned.job(base, &mut table.places)
        };
        let chosen = choice::choose(&job, &table.places, now);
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
