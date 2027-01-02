use super::{opaque, Dispatcher, TickReport, Why, DAY_MS};
use crate::work_ops::same_org;
use notchling_work::bots::build_caps::{admit_new, Capped};
use notchling_work::bots::build_state::build_run_key;
use notchling_work::bots::plan_runs::run_key;
use notchling_work::bots::templates::{self, level_allows, ITEM_STATE_PREFIX, PLAN_RECIPE};
use notchling_work::bots::{Ask, Instance, Level, RunStart, State, Trigger, TriggerKind, WorkItem};
use std::collections::HashSet;
use std::sync::Arc;

pub const PLAN_DAILY_CAP: u32 = 5;
pub const BUILD_PREFIX: &str = "build_";

fn why_capped(capped: Capped) -> Why {
    match capped {
        Capped::NewToday => Why::Capped,
        Capped::Building => Why::Building,
        Capped::PrsWaiting => Why::PrsWaiting,
    }
}

fn state_of(trigger: &Trigger) -> Option<State> {
    let TriggerKind::Event { name } = &trigger.kind else {
        return None;
    };
    name.strip_prefix(ITEM_STATE_PREFIX).and_then(State::parse)
}

impl Dispatcher {
    pub(super) fn scan_items(
        self: &Arc<Self>,
        instances: &[Instance],
        now: i64,
        generation: u64,
        resumed: &HashSet<String>,
        report: &mut TickReport,
    ) {
        for instance in instances {
            if instance.level == Level::Off {
                continue;
            }
            match self.parts.store.paused(&instance.bot, &instance.project) {
                Ok(false) => {}
                Ok(true) => continue,
                Err(_) => {
                    report.skip(Why::Store);
                    continue;
                }
            }
            let Ok(triggers) = self
                .parts
                .store
                .list_triggers(&instance.bot, &instance.project)
            else {
                report.skip(Why::Store);
                continue;
            };
            let allowed = |t: &&Trigger| level_allows(&instance.bot, &t.recipe, instance.level);
            for trigger in triggers.iter().filter(|t| t.on).filter(allowed) {
                let Some(state) = state_of(trigger) else {
                    continue;
                };
                let Ok(mut items) = self
                    .parts
                    .store
                    .list_items(Some(&instance.project), Some(state))
                else {
                    report.skip(Why::Store);
                    continue;
                };
                if state == State::Building && trigger.recipe.starts_with(BUILD_PREFIX) {
                    let listed = self
                        .parts
                        .store
                        .list_items(Some(&instance.project), Some(State::Review));
                    match listed {
                        Ok(reviewing) => items.extend(reviewing),
                        Err(_) => report.skip(Why::Store),
                    }
                }
                for item in items {
                    if item.held
                        || resumed.contains(&item.id)
                        || !same_org(&item.organization, &instance.organization)
                    {
                        continue;
                    }
                    self.fire_item(instance, trigger, &item, (now, generation), report);
                }
            }
        }
    }

    pub(super) fn reopen_plans(&self, instances: &[Instance]) {
        let mut seen = HashSet::new();
        for instance in instances {
            let plans = instance.bot == templates::planner().bot
                && level_allows(&instance.bot, PLAN_RECIPE, instance.level);
            if !plans || !seen.insert(instance.project.as_str()) {
                continue;
            }
            let Ok(items) = self.parts.store.list_items(
                Some(&instance.project),
                Some(State::WaitingForYou(Ask::Plan)),
            ) else {
                continue;
            };
            for item in items {
                if item.held || !same_org(&item.organization, &instance.organization) {
                    continue;
                }
                let _ = self.parts.plans.reopen(&item);
            }
        }
    }

    fn build_powers(&self, instance: &Instance, now: i64) -> bool {
        matches!(
            self.parts.store.grant_powers(&instance.bot, &instance.project, now),
            Ok(Some(found)) if notchling_work::bots::grants::covers(&found.powers)
                && notchling_work::bots::grants::runnable(&found.powers)
        )
    }

    fn leased(&self, item: &str, now: i64) -> bool {
        self.lock().still_works_on(item)
            || matches!(self.parts.store.lease(item), Ok(Some(lease)) if lease.expires > now)
    }

    pub(super) fn check_plan_cap(&self, project: &str, now: i64) -> Result<(), Why> {
        match self.parts.store.plan_runs_since(project, now - DAY_MS) {
            Ok(count) if count >= PLAN_DAILY_CAP => Err(Why::Capped),
            Ok(_) => Ok(()),
            Err(_) => Err(Why::Store),
        }
    }

    pub(super) fn check_build_caps(
        &self,
        project: &str,
        item: &WorkItem,
        now: i64,
    ) -> Result<(), Why> {
        let started = self
            .parts
            .store
            .build_state(&item.id)
            .map(|b| b.writer_runs > 0)
            .map_err(|_| Why::Store)?;
        if started {
            return Ok(());
        }
        let load = self
            .parts
            .store
            .build_load(project, now, DAY_MS)
            .map_err(|_| Why::Store)?;
        admit_new(&load).map_err(why_capped)
    }

    fn fire_item(
        self: &Arc<Self>,
        instance: &Instance,
        trigger: &Trigger,
        item: &WorkItem,
        (now, generation): (i64, u64),
        report: &mut TickReport,
    ) {
        if self.leased(&item.id, now) {
            return;
        }
        let item = match self.parts.store.get_item(&item.id) {
            Ok(Some(fresh)) if !fresh.held && fresh.state == item.state => fresh,
            Ok(_) => return,
            Err(_) => {
                report.skip(Why::Store);
                return;
            }
        };
        let item = &item;
        let Some(recipe) = self.parts.recipes.get(&trigger.recipe) else {
            return;
        };
        let building = trigger.recipe.starts_with(BUILD_PREFIX);
        if building && !crate::bots_build_reads::recipe_fits(&trigger.recipe, item.spec.as_deref())
        {
            return;
        }
        let reviewing = building && item.state == State::Review;
        let wait = reviewing
            .then(|| recipe.review_wait(&self.parts.store, &item.id, now))
            .flatten();
        if reviewing && wait.is_none() {
            return;
        }
        let counted = if building {
            self.parts.store.build_attempts(&item.id)
        } else {
            self.parts.store.plan_attempts(&item.id)
        };
        let Ok(attempts) = counted else {
            report.skip(Why::Store);
            return;
        };
        let id = if building {
            format!("run-build-{}-{}", opaque(&item.id), attempts.ended)
        } else {
            format!("run-{}-{}", opaque(&item.id), attempts.ended)
        };
        if matches!(self.parts.store.get_run(&id), Ok(Some(_))) {
            return;
        }
        let of = (instance, recipe.as_ref());
        let waits = |why, said| self.note_wait(&item.id, of, (why, said), (now, now));
        if self.lock().holds.contains_key(&trigger.id) {
            self.note_held(&item.id, of, trigger, now);
            self.note_skip(trigger, now, Why::Held, report);
            return;
        }
        if building && !self.build_powers(instance, now) {
            waits(Why::NoGrant, None);
            self.skip_fire(trigger, now, Why::NoGrant, report);
            return;
        }
        let capped = if building {
            self.check_build_caps(&instance.project, item, now)
        } else {
            self.check_plan_cap(&instance.project, now)
        };
        if let Err(why) = capped {
            waits(why, None);
            self.skip_fire(trigger, now, why, report);
            return;
        }
        if let Some(Err((why, said))) = wait {
            waits(why, Some(said.clone()));
            self.note_skip(trigger, now, why, report);
            self.record_hold(&trigger.id, now, why, Some(said));
            return;
        }
        let items = vec![item.id.clone()];
        let target = if reviewing {
            (crate::bots_digest::TOOL.to_string(), String::new())
        } else {
            recipe.target()
        };
        if let Err(why) = self.admit_on((true, target), instance, recipe.as_ref(), &items, now) {
            waits(why, None);
            self.skip_fire(trigger, now, why, report);
            return;
        }
        if !self.permitted(instance, trigger, generation) {
            self.note_skip(trigger, now, Why::Held, report);
            return;
        }
        let key = if building {
            build_run_key(&item.id, attempts.ended)
        } else {
            run_key(&item.id, attempts.ended)
        };
        let run = self.new_run(id, key, trigger, Some(item.id.clone()));
        match self.parts.store.start_run(&run) {
            Ok(RunStart::Existing(_)) => {}
            Ok(RunStart::Started(run)) => {
                if self.launch(instance, trigger, recipe, run, items, (now, generation)) {
                    self.clear_hold(&trigger.id);
                    report.fired += 1;
                    self.lock().served.insert(instance.project.clone(), now);
                } else {
                    self.skip_fire(trigger, now, Why::Lease, report);
                }
            }
            Err(_) => self.skip_fire(trigger, now, Why::Store, report),
        }
    }
}

#[cfg(test)]
#[path = "dispatch_items_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "dispatch_build_tests.rs"]
mod build_tests;
