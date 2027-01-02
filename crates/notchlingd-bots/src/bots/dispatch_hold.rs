use super::*;
use crate::bots_dispatch::items::BUILD_PREFIX;
use notchling_work::bots::plan_runs::KEY_PREFIX;
use notchling_work::bots::templates::{only_active, PLAN_RECIPE};
use notchling_work::bots::{Detail, State};

impl Dispatcher {
    pub(super) fn permitted(
        &self,
        instance: &Instance,
        trigger: &Trigger,
        generation: u64,
    ) -> bool {
        let (store, bot, project) = (&self.parts.store, &instance.bot, &instance.project);
        self.parts.switches.bots.is_on()
            && self.generation.load(Ordering::SeqCst) == generation
            && !store.paused(bot, project).unwrap_or(false)
            && store
                .level_allows(bot, project, &trigger.recipe)
                .unwrap_or(false)
    }

    pub(super) fn slots_taken(&self, project: &str, recipe: &str) -> (usize, usize) {
        let live: Vec<(String, Vec<String>)> = self
            .lock()
            .live
            .values()
            .map(|l| {
                let held = l.held.lock().unwrap_or_else(|e| e.into_inner()).clone();
                (l.instance.project.clone(), held)
            })
            .collect();
        let builds = recipe.starts_with(BUILD_PREFIX);
        let taken: Vec<&str> = live
            .iter()
            .filter(|(_, held)| builds || !self.only_waits_for_ci(held))
            .map(|(project, _)| project.as_str())
            .collect();
        let here = taken.iter().filter(|p| **p == project).count();
        (taken.len(), here)
    }

    fn only_waits_for_ci(&self, held: &[String]) -> bool {
        !held.is_empty()
            && held.iter().all(|id| {
                let item = self.parts.store.get_item(id).ok().flatten();
                item.is_some_and(|i| {
                    i.state == State::Review && i.detail.as_deref() == Some(Detail::Ci.as_str())
                })
            })
    }

    pub(super) fn abandon(&self, run: &str, items: &[String], now: i64) {
        for item in items {
            let _ = self.parts.store.release(item, run);
        }
        let _ = self.parts.store.end_run(run, now, Outcome::Interrupted);
    }

    pub(super) fn release_items(&self, run: &str, live: &Live) {
        let held = live.held.lock().unwrap_or_else(|e| e.into_inner()).clone();
        for item in held {
            let _ = self.parts.store.release(&item, run);
        }
    }

    pub(super) fn finished(&self, run_id: &str, outcome: RecipeOutcome) {
        let (live, lineage) = {
            let mut inner = self.lock();
            let lineage = inner.lineage.remove(run_id);
            match inner.live.remove(run_id) {
                Some(live) => (live, lineage),
                None => return,
            }
        };
        let now = self.parts.clock.now_ms();
        let ended = match outcome {
            RecipeOutcome::Pass => Outcome::Pass,
            RecipeOutcome::Issues => Outcome::Issues,
            RecipeOutcome::Blocked => Outcome::Blocked,
            RecipeOutcome::Failed => Outcome::Failed,
            RecipeOutcome::Offline => Outcome::Offline,
            RecipeOutcome::LimitHit { .. } => Outcome::Parked,
        };
        let _ = self.parts.store.end_run(run_id, now, ended);
        let items = live.held.lock().unwrap_or_else(|e| e.into_inner()).clone();
        if let RecipeOutcome::LimitHit { resets_at } = outcome {
            for item in &items {
                let _ = self.parts.store.apply(
                    item,
                    ItemEvent::LimitHit { resets_at },
                    now,
                    Some(run_id),
                );
            }
            self.park(&live, items.clone(), (run_id, lineage.clone()), resets_at);
        }
        if outcome == RecipeOutcome::Offline {
            let items = live.held.lock().unwrap_or_else(|e| e.into_inner()).clone();
            self.back_off(&live, items, (run_id, lineage), now);
        }
        self.release_items(run_id, &live);
        let step = match outcome {
            RecipeOutcome::LimitHit { .. } => BotStep::Parked,
            RecipeOutcome::Failed => BotStep::Failed,
            _ => BotStep::Ended,
        };
        self.log(step, None, 1, Some(run_id));
    }

    fn back_off(
        &self,
        live: &Live,
        items: Vec<String>,
        (run_id, lineage): (&str, Option<(String, u32)>),
        now: i64,
    ) {
        let (origin, cycle) = lineage.unwrap_or_else(|| (run_id.to_string(), 0));
        let wait = (OFFLINE_BASE_MS << cycle.min(OFFLINE_DOUBLINGS)).min(OFFLINE_CAP_MS);
        self.lock().holds.insert(
            live.trigger.id.clone(),
            Hold {
                instance: live.instance.clone(),
                trigger: live.trigger.clone(),
                items,
                release_at: now + wait,
                since: now,
                reason: "The tool or network was offline; waiting to retry.",
                origin,
                cycle,
            },
        );
    }

    pub(super) fn park(
        &self,
        live: &Live,
        items: Vec<String>,
        (run_id, lineage): (&str, Option<(String, u32)>),
        resets_at: i64,
    ) {
        let (origin, cycle) = lineage.unwrap_or_else(|| (run_id.to_string(), 0));
        let now = self.parts.clock.now_ms();
        let day = now.div_euclid(DAY_MS);
        let mut unnotified = items.is_empty();
        for item in &items {
            unnotified |= self
                .parts
                .store
                .claim_park_notice(item, now)
                .unwrap_or(false);
        }
        let jitter = self
            .parts
            .jitter
            .between(JITTER_LOW_MS, JITTER_HIGH_MS)
            .clamp(JITTER_LOW_MS, JITTER_HIGH_MS);
        let mut inner = self.lock();
        inner.holds.insert(
            live.trigger.id.clone(),
            Hold {
                instance: live.instance.clone(),
                trigger: live.trigger.clone(),
                items,
                release_at: resets_at + jitter,
                since: now,
                reason: "The model's usage limit was reached.",
                origin,
                cycle,
            },
        );
        let fresh = unnotified && inner.noticed.insert((live.tool.clone(), day));
        let parked = inner.holds.len();
        drop(inner);
        if fresh {
            self.parts
                .notices
                .limit_reached(&live.tool, day, resets_at, parked);
            self.log(BotStep::Noticed, None, 1, None);
        }
    }

    pub(super) fn release_holds(
        self: &Arc<Self>,
        now: i64,
        generation: u64,
        report: &mut TickReport,
    ) -> HashSet<String> {
        let due_now: Vec<(String, Hold)> = {
            let mut inner = self.lock();
            inner.noticed.retain(|(_, day)| (day + 1) * DAY_MS > now);
            inner.unreadable.retain(|(_, day)| (day + 1) * DAY_MS > now);
            let ids: Vec<String> = inner
                .holds
                .iter()
                .filter(|(_, h)| h.release_at <= now)
                .map(|(id, _)| id.clone())
                .collect();
            ids.into_iter()
                .filter_map(|id| inner.holds.remove(&id).map(|h| (id, h)))
                .collect()
        };
        let mut resumed = HashSet::new();
        for (id, hold) in due_now {
            if !self.still_wanted(&hold) {
                continue;
            }
            if self.is_paused(&hold.instance) || !self.resume(&hold, now, generation, report) {
                self.lock().holds.insert(id, hold);
            } else {
                resumed.extend(hold.items);
            }
        }
        resumed
    }

    fn can_run(&self, bot: &str) -> bool {
        self.bot_filter.get().is_none_or(|runs| runs(bot))
    }

    pub(super) fn notice_grants(&self, instance: &Instance, now: i64) {
        if !self.can_run(&instance.bot) {
            return;
        }
        let Ok(grants) = self
            .parts
            .store
            .live_grants(&instance.bot, &instance.project, now)
        else {
            return;
        };
        for grant in grants {
            let today = grant.expires_at.div_euclid(DAY_MS) == now.div_euclid(DAY_MS);
            if !today && grant.expires_at - now > GRANT_WARN_MS {
                continue;
            }
            let key = |today: bool| {
                (
                    instance.bot.clone(),
                    instance.project.clone(),
                    grant.card_id.clone(),
                    today,
                )
            };
            let fresh = {
                let mut inner = self.lock();
                if today {
                    inner.granted.insert(key(false));
                }
                inner.granted.insert(key(today))
            };
            if fresh {
                if let Some(renew) = self.renewal.get() {
                    renew(&instance.bot, &instance.project, grant.expires_at);
                }
                self.parts.notices.grant_ending(
                    &instance.bot,
                    &instance.project,
                    &grant.card_id,
                    today,
                );
                self.log(BotStep::Noticed, None, 1, None);
            }
        }
    }

    pub(super) fn is_paused(&self, instance: &Instance) -> bool {
        self.parts
            .store
            .paused(&instance.bot, &instance.project)
            .unwrap_or(false)
    }

    pub(super) fn still_wanted(&self, hold: &Hold) -> bool {
        let Ok(instances) = self
            .parts
            .store
            .list_instances(Some(&hold.instance.project), None)
        else {
            return true;
        };
        let level_on = instances
            .iter()
            .filter(|i| i.bot == hold.instance.bot)
            .any(|i| level_allows(&i.bot, &hold.trigger.recipe, i.level));
        if !level_on {
            return false;
        }
        match self
            .parts
            .store
            .list_triggers(&hold.instance.bot, &hold.instance.project)
        {
            Ok(list) => list.iter().any(|t| t.id == hold.trigger.id && t.on),
            Err(_) => true,
        }
    }

    pub(super) fn resume(
        self: &Arc<Self>,
        hold: &Hold,
        now: i64,
        generation: u64,
        report: &mut TickReport,
    ) -> bool {
        let Some(recipe) = self.parts.recipes.get(&hold.trigger.recipe) else {
            return true;
        };
        if let Err(why) = self.admit(&hold.instance, recipe.as_ref(), &hold.items, now) {
            let said = said_of(why, recipe.as_ref());
            self.record_hold(&hold.trigger.id, hold.since, why, said.clone());
            for item in &hold.items {
                let of = (&hold.instance, recipe.as_ref());
                self.note_wait(item, of, (why, said.clone()), (hold.since, now));
            }
            report.skip(why);
            return false;
        }
        if !self.permitted(&hold.instance, &hold.trigger, generation) {
            return false;
        }
        let cycle = hold.cycle + 1;
        let item = hold.items.first().cloned();
        let key = match item.as_deref() {
            Some(item) if hold.trigger.recipe == PLAN_RECIPE => {
                if let Err(why) = self.check_plan_cap(&hold.instance.project, now) {
                    let of = (&hold.instance, recipe.as_ref());
                    self.note_wait(item, of, (why, None), (hold.since, now));
                    report.skip(why);
                    return false;
                }
                let Ok(attempts) = self.parts.store.plan_attempts(item) else {
                    report.skip(Why::Store);
                    return false;
                };
                let item_cycle = attempts.ended.max(i64::from(cycle));
                format!("{KEY_PREFIX}{item}:r{item_cycle}")
            }
            _ => format!("resume:{}:{cycle}", hold.origin),
        };
        let id = format!("run-resume-{}-{cycle}", hold.origin);
        let run = self.new_run(id, key, &hold.trigger, item);
        match self.parts.store.start_run(&run) {
            Ok(RunStart::Existing(_)) => true,
            Ok(RunStart::Started(run)) => {
                self.lock()
                    .lineage
                    .insert(run.id.clone(), (hold.origin.clone(), cycle));
                for item in &hold.items {
                    let _ = self
                        .parts
                        .store
                        .apply(item, ItemEvent::LimitReset, now, Some(&run.id));
                }
                let started = self.launch(
                    &hold.instance,
                    &hold.trigger,
                    recipe,
                    run,
                    hold.items.clone(),
                    (now, generation),
                );
                if started {
                    self.clear_hold(&hold.trigger.id);
                    report.resumed += 1;
                } else {
                    self.record_hold(&hold.trigger.id, now, Why::Lease, None);
                    report.skip(Why::Lease);
                }
                true
            }
            Err(_) => {
                report.skip(Why::Store);
                false
            }
        }
    }

    pub(super) fn beat(&self, now: i64) {
        let _ = self.parts.store.sweep(now);
        let due: Vec<(String, Vec<String>, CancelToken)> = {
            let mut inner = self.lock();
            inner
                .live
                .iter_mut()
                .filter(|(_, live)| now - live.last_beat >= BEAT_EVERY_MS)
                .map(|(run, live)| {
                    live.last_beat = now;
                    let held = live.held.lock().unwrap_or_else(|e| e.into_inner()).clone();
                    (run.clone(), held, live.cancel.clone())
                })
                .collect()
        };
        for (run, held, cancel) in due {
            for item in held {
                if self
                    .parts
                    .store
                    .heartbeat(&item, &run, now, LEASE_TTL_MS)
                    .is_err()
                {
                    cancel.cancel();
                }
            }
        }
    }

    fn stop_verifier(&self, project: Option<&str>) -> usize {
        self.verifier
            .get()
            .and_then(std::sync::Weak::upgrade)
            .map_or(0, |v| v.stop(project))
    }

    pub fn stop_all(&self) {
        self.stop_verifier(None);
        self.generation.fetch_add(1, Ordering::SeqCst);
        let stopped: Vec<(String, Live)> = {
            let mut inner = self.lock();
            let ids: Vec<String> = inner.live.keys().cloned().collect();
            ids.into_iter()
                .filter_map(|id| inner.take_out(&id).map(|l| (id, l)))
                .collect()
        };
        self.end_stopped(stopped);
    }

    pub fn stop_item(&self, item: &str) -> bool {
        let stopped: Vec<(String, Live)> = {
            let mut inner = self.lock();
            let ids: Vec<String> = inner
                .live
                .iter()
                .filter(|(_, l)| {
                    l.held
                        .lock()
                        .unwrap_or_else(|e| e.into_inner())
                        .iter()
                        .any(|h| h == item)
                })
                .map(|(id, _)| id.clone())
                .collect();
            ids.into_iter()
                .filter_map(|id| inner.take_out(&id).map(|l| (id, l)))
                .collect()
        };
        let any = !stopped.is_empty();
        self.end_stopped(stopped);
        any
    }

    pub fn stop_project(&self, project: &str) -> usize {
        let stopped: Vec<(String, Live)> = {
            let mut inner = self.lock();
            let ids: Vec<String> = inner
                .live
                .iter()
                .filter(|(_, l)| l.instance.project == project)
                .map(|(id, _)| id.clone())
                .collect();
            ids.into_iter()
                .filter_map(|id| inner.take_out(&id).map(|l| (id, l)))
                .collect()
        };
        let count = stopped.len() + self.stop_verifier(Some(project));
        self.end_stopped(stopped);
        count
    }

    pub fn stop_lowered(&self, project: Option<&str>) -> usize {
        let working: Vec<(String, Instance, String)> = self
            .lock()
            .live
            .iter()
            .map(|(id, l)| (id.clone(), l.instance.clone(), l.trigger.recipe.clone()))
            .collect();
        let lowered: Vec<String> = working
            .into_iter()
            .filter(|(_, i, recipe)| {
                project.is_none_or(|p| p == i.project)
                    && only_active(&i.bot, recipe)
                    && matches!(
                        self.parts.store.level_allows(&i.bot, &i.project, recipe),
                        Ok(false)
                    )
            })
            .map(|(id, _, _)| id)
            .collect();
        let stopped: Vec<(String, Live)> = {
            let mut inner = self.lock();
            lowered
                .into_iter()
                .filter_map(|id| inner.take_out(&id).map(|l| (id, l)))
                .collect()
        };
        let count = stopped.len();
        self.end_stopped(stopped);
        count
    }

    pub(super) fn end_stopped(&self, stopped: Vec<(String, Live)>) {
        let now = self.parts.clock.now_ms();
        for (id, live) in &stopped {
            live.cancel.cancel();
            let _ = self.parts.store.end_run(id, now, Outcome::Interrupted);
            self.release_items(id, live);
        }
        if !stopped.is_empty() {
            self.log(BotStep::Interrupted, None, stopped.len() as u64, None);
        }
    }

    pub fn reconcile(&self) {
        let now = self.parts.clock.now_ms();
        if self.parts.store.give_first_triggers(now).is_err() {
            self.log(BotStep::Failed, Some(Why::Store), 1, None);
        }
        let mut interrupted = 0u64;
        let stop = self.session_stop.get();
        let mut sessions = Vec::new();
        if let Ok(open) = self.parts.store.open_runs() {
            for run in open {
                if self.lock().live.contains_key(&run.id) {
                    continue;
                }
                if stop.is_some() {
                    sessions.extend(self.parts.store.run_sessions(&run.id).unwrap_or_default());
                }
                if self
                    .parts
                    .store
                    .end_run(&run.id, now, Outcome::Interrupted)
                    .is_ok()
                {
                    interrupted += 1;
                }
            }
        }
        let mut freed = 0u64;
        if let Ok(expired) = self.parts.store.expired(now) {
            for lease in expired {
                if self.lock().live.contains_key(&lease.holder) {
                    continue;
                }
                if self
                    .parts
                    .store
                    .release(&lease.item, &lease.holder)
                    .unwrap_or(false)
                {
                    let _ = self.parts.store.append_event(&LogEvent {
                        n: 0,
                        by: "code".to_string(),
                        card: None,
                        device: None,
                        item: lease.item.clone(),
                        at: now,
                        kind: EventKind::LeaseExpired,
                        from: None,
                        to: None,
                        run: Some(lease.holder.clone()),
                        count: None,
                    });
                    freed += 1;
                }
            }
        }
        if interrupted > 0 {
            self.log(BotStep::Interrupted, None, interrupted, None);
        }
        if freed > 0 {
            self.log(BotStep::Tick, None, freed, None);
        }
        if let Some(stop) = stop.cloned().filter(|_| !sessions.is_empty()) {
            let _ = std::thread::Builder::new()
                .name("notchling-bot-orphan-stop".into())
                .spawn(move || {
                    for session in sessions {
                        stop.stop(&session);
                    }
                });
        }
    }
}

impl crate::bots_ports::ProjectStop for Dispatcher {
    fn stop_project(&self, project: &str) -> usize {
        Dispatcher::stop_project(self, project)
    }

    fn stop_item(&self, item: &str) -> bool {
        Dispatcher::stop_item(self, item)
    }

    fn stop_lowered(&self, project: &str) -> usize {
        Dispatcher::stop_lowered(self, Some(project))
    }
}
