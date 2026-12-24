use super::revert_pass::Pass;
use super::revert_watch::timeout_of;
use super::Train;
use notchling_work::delivery::config::Config;
use notchling_work::delivery::revert;
use notchling_work::delivery::train::host::{HostError, Moved, GONE};
use notchling_work::delivery::train::landed::{Ground, QUIET};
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
            let landed = match self.host.on_main(repo, &config.branch, &landing.sha) {
                Err(HostError::Unavailable(why)) if why == GONE => false,
                answer => answer.map_err(text)?,
            };
            return Ok(match landed {
                true => Observation::Landed,
                false => Observation::MainMoved,
            });
        }
        let now = self.now();
        let over = landing.waited != 0 && now.saturating_sub(landing.waited) >= timeout_of(config);
        if pass.is_none() && self.revert_is_open(repo, &landing.members) && !over {
            return Ok(Observation::Waits { now });
        }
        let unasked = self.needs_a_person(repo, config, &landing.members, pass)?;
        if let Some(number) = unasked.first() {
            let reason = format!("the revert #{number} waits for a person's approval");
            return Ok(Observation::NotAllowed { reason });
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
            return self.clear(repo, config, state, landing, over);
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
        over: bool,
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
        let records = revert::ready(self.data_dir(), &repo.full())?;
        if records.iter().any(|record| record.holds_up(now, timeout)) {
            return Ok(Observation::Waits { now });
        }
        let names = &config.checks.train;
        let base = self.look(repo, &landing.base, state.mark_of(&landing.base), names)?;
        let came = records.iter().find(|r| r.sha == landing.base).map(|r| r.at);
        let quiet =
            came.is_some() || (landing.waited != 0 && now.saturating_sub(landing.waited) >= QUIET);
        let found = match base.settled(names, came.unwrap_or(0), now) {
            Some(found) if quiet || found.absent.is_empty() => found,
            _ if over => base.of(names),
            _ => return Ok(Observation::Waits { now }),
        };
        Ok(Observation::Cleared(Ground::new(mark(self)?, found)))
    }
}
