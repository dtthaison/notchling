use super::{Dispatcher, Hold, Instance, Recipe, Trigger, Why, DAY_MS};
use crate::bots_ports::Waiting;
use std::collections::{BTreeMap, HashMap, HashSet};

const TELL_AFTER_MS: i64 = 60 * 60_000;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Wait {
    pub(crate) project: String,
    pub(crate) bot: String,
    pub(crate) why: Why,
    pub(crate) text: String,
    pub(crate) since: i64,
    pub(crate) until: Option<i64>,
    seen: i64,
}

#[derive(Default)]
pub(super) struct Waits {
    items: BTreeMap<String, Wait>,
    told: HashMap<String, (i64, HashSet<String>)>,
}

impl Why {
    fn told_when_it_lasts(self) -> bool {
        matches!(
            self,
            Why::FiveHour
                | Why::Weekly
                | Why::LimitReached
                | Why::NoAccount
                | Why::SignIn
                | Why::AccountHit
                | Why::Sessions
                | Why::SessionsInProject
                | Why::Cards
                | Why::Capped
                | Why::Building
                | Why::PrsWaiting
        )
    }

    fn of_project(self) -> bool {
        matches!(
            self,
            Why::SessionsInProject | Why::Capped | Why::Building | Why::PrsWaiting
        )
    }
}

impl Wait {
    fn key(&self) -> String {
        let project = if self.why.of_project() {
            &self.project
        } else {
            ""
        };
        format!("{:?}:{project}", self.why)
    }
}

impl Dispatcher {
    fn resets_at(&self, why: Why, recipe: &dyn Recipe) -> Option<i64> {
        if !matches!(why, Why::FiveHour | Why::Weekly) {
            return None;
        }
        let (tool, model) = recipe.target();
        let got = self
            .parts
            .limits
            .reading_for(&tool, &model, recipe.delegated());
        let reading = got.ok().flatten()?.reading;
        let at = match why {
            Why::FiveHour => reading.five_hour_resets_at,
            _ => reading.weekly_resets_at,
        };
        at.map(|secs| (secs * 1000.0) as i64)
    }

    pub(super) fn note_wait(
        &self,
        item: &str,
        (instance, recipe): (&Instance, &dyn Recipe),
        (why, said): (Why, Option<String>),
        (from, now): (i64, i64),
    ) {
        let until = self.resets_at(why, recipe);
        let text = said.unwrap_or_else(|| why.plain().to_string());
        self.keep_wait(item, instance, (why, text, until), (from, now));
    }

    pub(super) fn note_held(
        &self,
        item: &str,
        (instance, recipe): (&Instance, &dyn Recipe),
        trigger: &Trigger,
        now: i64,
    ) {
        let (refused, held) = {
            let inner = self.lock();
            let refused = inner.trigger_holds.get(&trigger.id).cloned();
            let held = inner.holds.get(&trigger.id);
            (refused, held.map(|h: &Hold| (h.reason, h.release_at)))
        };
        if let Some((_, why, said)) = refused {
            self.note_wait(item, (instance, recipe), (why, said), (now, now));
        } else if let Some((reason, until)) = held {
            let wait = (Why::Held, reason.to_string(), Some(until));
            self.keep_wait(item, instance, wait, (now, now));
        }
    }

    fn keep_wait(
        &self,
        item: &str,
        instance: &Instance,
        (why, text, until): (Why, String, Option<i64>),
        (from, now): (i64, i64),
    ) {
        let mut inner = self.lock();
        let earlier = inner.waits.items.get(item).map(|w| w.since);
        let since = earlier.map_or(from, |at| at.min(from));
        let wait = Wait {
            project: instance.project.clone(),
            bot: instance.bot.clone(),
            why,
            text,
            since,
            until,
            seen: now,
        };
        inner.waits.items.insert(item.to_string(), wait);
    }

    pub(super) fn tell_waits(&self, now: i64) {
        let mut inner = self.lock();
        let Waits { items, told } = &mut inner.waits;
        items.retain(|_, w| w.seen == now);
        told.retain(|_, (at, _)| now - *at < DAY_MS);
        let mut groups: BTreeMap<String, Vec<(&String, &Wait)>> = BTreeMap::new();
        for (id, w) in items.iter().filter(|(_, w)| w.why.told_when_it_lasts()) {
            groups.entry(w.key()).or_default().push((id, w));
        }
        let mut open = Vec::new();
        for (key, waiting) in groups {
            let Some((item, oldest)) = waiting.iter().min_by_key(|(_, w)| w.since) else {
                continue;
            };
            let known = told
                .get(&key)
                .is_some_and(|(_, ids)| waiting.iter().any(|(id, _)| ids.contains(*id)));
            if !known {
                if now - oldest.since < TELL_AFTER_MS {
                    continue;
                }
                told.insert(key.clone(), (now, HashSet::new()));
            }
            let Some((at, ids)) = told.get_mut(&key) else {
                continue;
            };
            ids.extend(waiting.iter().map(|(id, _)| (*id).clone()));
            open.push(Waiting {
                key,
                item: (*item).clone(),
                project: oldest.project.clone(),
                why: oldest.text.clone(),
                since: oldest.since,
                until: oldest.until,
                more: waiting.len() - 1,
                told_at: *at,
            });
        }
        drop(inner);
        self.parts.notices.waits(&open, now);
    }

    pub(crate) fn wait_of(&self, item: &str) -> Option<Wait> {
        let on = self.parts.switches.bots.is_on();
        on.then(|| self.lock().waits.items.get(item).cloned())?
    }

    pub(crate) fn longest_wait(&self, bot: &str, project: &str) -> Option<Wait> {
        let inner = self.lock();
        let own = |w: &&Wait| w.bot == bot && w.project == project;
        let waits = inner.waits.items.values().filter(own);
        waits.min_by_key(|w| w.since).cloned()
    }
}

#[cfg(test)]
#[path = "dispatch_waits_tests.rs"]
mod tests;
