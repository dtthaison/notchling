use super::{lock, Train};
use notchling_work::delivery::evidence::Facts;
use notchling_work::delivery::shadow::{self, End};
use notchling_work::delivery::tier::Tier;
use notchling_work::delivery::train::types::ReadyPull;
use notchling_work::github::Repo;
use std::collections::BTreeSet;

pub const EVERY_SECS: u64 = 600;

impl Train {
    #[cfg(any(test, feature = "testkit"))]
    pub fn shadow(&self, repo: &Repo) -> Result<usize, String> {
        let config = self.config(repo)?;
        let main = self
            .host
            .main_tip(repo, &config.branch)
            .map_err(|e| e.to_string())?;
        let pulls = self.host.ready(repo, &config).map_err(|e| e.to_string())?;
        self.shadow_with(repo, &main, &pulls)
    }

    pub fn shadow_with(
        &self,
        repo: &Repo,
        main: &str,
        pulls: &[ReadyPull],
    ) -> Result<usize, String> {
        let project = repo.full();
        let now = self.now();
        {
            let mut last = lock(&self.shadowed);
            if last
                .get(&project)
                .is_some_and(|at| now.saturating_sub(*at) < EVERY_SECS)
            {
                return Ok(0);
            }
            last.insert(project.clone(), now);
        }
        let mut seen = BTreeSet::new();
        for pull in pulls.iter().filter(|p| !p.draft) {
            let facts = Facts {
                ci_green: pull.checks_green,
                ci_main: (pull.checks_green && pull.base_resolvable).then(|| main.to_string()),
                main: Some(main.to_string()),
                ..Facts::default()
            };
            let tier = if pull.alone { Tier::T2 } else { Tier::T1 };
            let judgement = shadow::would_merge(tier, pull.alone, &facts);
            shadow::observe(
                &self.data_dir,
                &project,
                pull.number,
                &pull.head,
                &judgement,
                now,
            )?;
            seen.insert(pull.number);
        }
        let mut settled = 0;
        for number in shadow::open_pulls(&self.data_dir, &project)? {
            if seen.contains(&number) {
                continue;
            }
            let end = self
                .host
                .pull_end(repo, number)
                .map_err(|e| e.to_string())?;
            if end != End::Open {
                shadow::settle(&self.data_dir, &project, number, end, now)?;
                settled += 1;
            }
        }
        Ok(seen.len() + settled)
    }
}
