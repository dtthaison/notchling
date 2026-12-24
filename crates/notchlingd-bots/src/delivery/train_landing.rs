use super::revert_pass::Pass;
use super::revert_watch::timeout_of;
use super::Train;
use notchling_work::delivery::config::Config;
use notchling_work::delivery::revert;
use notchling_work::delivery::train::host::{HostError, Moved};
use notchling_work::delivery::train::landed::Ground;
use notchling_work::delivery::train::machine::{Landing, Observation, State as TrainState};
use notchling_work::delivery::train::{recheck, store};
use notchling_work::github::Repo;

fn text(error: HostError) -> String {
    error.to_string()
}

impl Train {
    pub(super) fn land(
        &self,
        repo: &Repo,
        config: &Config,
        state: &TrainState,
        landing: &Landing,
        pass: Option<&Pass>,
    ) -> Result<Observation, String> {
        let tip = self.tip_of(repo, config)?;
        if tip == landing.sha {
            return Ok(Observation::Landed);
        }
        if tip != landing.base {
            return Ok(Observation::MainMoved);
        }
        if pass.is_none() && self.revert_is_open(repo, &landing.members) {
            return Ok(Observation::Waits { now: self.now() });
        }
        let mut held = state.clone();
        if let Some(kept) = store::load(self.data_dir(), &repo.full())? {
            held.holds = kept.holds;
        }
        if held.blocked(&landing.members) {
            return Ok(Observation::MainMoved);
        }
        if let Err(reason) = self.may_land(repo) {
            if !pass.is_some_and(|p| p.lands(&landing.members)) {
                return Ok(Observation::NotAllowed { reason });
            }
        }
        if revert::runs(config) && landing.ground.is_none() {
            return self.clear(repo, config, state, landing);
        }
        let mut seen = self
            .host
            .recheck(repo, config, &landing.members)
            .map_err(text)?;
        if let Some(pass) = pass {
            pass.mark_standing(&mut seen);
        }
        let refusals = recheck::judge(&landing.members, &seen);
        if !refusals.is_empty() {
            return Ok(Observation::Refused { refusals });
        }
        let moved = self
            .host
            .fast_forward(repo, &config.branch, &landing.base, &landing.sha)
            .map_err(text)?;
        Ok(match moved {
            Moved::Landed => Observation::Landed,
            Moved::MainMoved => Observation::MainMoved,
        })
    }

    fn clear(
        &self,
        repo: &Repo,
        config: &Config,
        state: &TrainState,
        landing: &Landing,
    ) -> Result<Observation, String> {
        let mark =
            |train: &Train| Ok::<u64, String>(train.look(repo, &landing.sha, 0, &[])?.last_id);
        if self.undoes(repo, &landing.members).is_some() {
            return Ok(Observation::Cleared(Ground {
                mark: mark(self)?,
                ..Ground::default()
            }));
        }
        let now = self.now();
        let timeout = timeout_of(config);
        let unsettled = revert::ready(self.data_dir(), &repo.full())?
            .iter()
            .any(|record| record.holds_up(now, timeout));
        if unsettled {
            return Ok(Observation::Waits { now });
        }
        let names = &config.checks.train;
        let base = self.look(repo, &landing.base, state.mark_of(&landing.base), names)?;
        let over = landing.waited != 0 && now.saturating_sub(landing.waited) >= timeout;
        let found = match base.settled(names, 0, now) {
            Some(found) => found,
            None if over => base.of(names),
            None => return Ok(Observation::Waits { now }),
        };
        Ok(Observation::Cleared(Ground::new(mark(self)?, found)))
    }
}
