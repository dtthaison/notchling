use super::{opaque, said_of, Dispatcher, TickReport, Why};
use crate::bots_recipe::Recipe;
use notchling_events::kinds::bots::{BotStep, BotWhy};
use notchling_work::bots::templates::level_allows;
use notchling_work::bots::RunStart;
use std::sync::atomic::Ordering;
use std::sync::Arc;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NowRefusal {
    Off,
    NoBot,
    Paused,
    NoTrigger,
    Busy,
    Skipped(Why),
}

impl NowRefusal {
    fn event(self) -> BotWhy {
        match self {
            NowRefusal::Off => BotWhy::SwitchOff,
            NowRefusal::NoBot => BotWhy::NoBot,
            NowRefusal::Paused => BotWhy::Paused,
            NowRefusal::NoTrigger => BotWhy::NoTrigger,
            NowRefusal::Busy => BotWhy::Overlap,
            NowRefusal::Skipped(why) => why.event(),
        }
    }
}

impl Dispatcher {
    pub(crate) fn note_refusal(&self, bot: &str, project: &str, recipe: &str, refusal: NowRefusal) {
        if let NowRefusal::Skipped(why) = refusal {
            let now = self.parts.clock.now_ms();
            let triggers = self.parts.store.list_triggers(bot, project);
            for trigger in triggers.unwrap_or_default() {
                if trigger.recipe == recipe && trigger.on {
                    self.note_skip(&trigger, now, why, &mut TickReport::default());
                    if why == Why::Store {
                        self.record_hold(&trigger.id, now, why, None);
                    }
                }
            }
        }
        self.log_why(BotStep::Skipped, Some(refusal.event()), 1, None);
    }

    pub(crate) fn run_now(
        self: &Arc<Self>,
        bot: &str,
        project: &str,
        recipe: &str,
        with: Option<Arc<dyn Recipe>>,
    ) -> Result<String, NowRefusal> {
        if !self.parts.switches.bots.is_on() {
            return Err(NowRefusal::Off);
        }
        let generation = self.generation.load(Ordering::SeqCst);
        let now = self.parts.clock.now_ms();
        let store = &self.parts.store;
        let skipped = |_| NowRefusal::Skipped(Why::Store);
        let instance = store
            .list_instances(Some(project), None)
            .map_err(skipped)?
            .into_iter()
            .find(|i| i.bot == bot && level_allows(bot, recipe, i.level))
            .ok_or(NowRefusal::NoBot)?;
        if store.paused(bot, project).map_err(skipped)? {
            return Err(NowRefusal::Paused);
        }
        let trigger = store
            .list_triggers(bot, project)
            .map_err(skipped)?
            .into_iter()
            .find(|t| t.recipe == recipe && t.on)
            .ok_or(NowRefusal::NoTrigger)?;
        let recipe = with
            .or_else(|| self.parts.recipes.get(&trigger.recipe))
            .ok_or(NowRefusal::NoTrigger)?;
        if self.lock().holds.contains_key(&trigger.id) {
            return Err(NowRefusal::Skipped(Why::Held));
        }
        if store.trigger_running(&trigger.id).map_err(skipped)? {
            return Err(NowRefusal::Busy);
        }
        let item = recipe.item(&trigger);
        let items: Vec<String> = item.iter().cloned().collect();
        if let Err(why) = self.admit_from(false, &instance, recipe.as_ref(), &items, now) {
            self.record_hold(&trigger.id, now, why, said_of(why, recipe.as_ref()));
            return Err(NowRefusal::Skipped(why));
        }
        if !self.permitted(&instance, &trigger, generation) {
            return Err(NowRefusal::Off);
        }
        let id = format!("run-{}-now-{now}", opaque(&trigger.id));
        let key = format!("now:{}:{now}", trigger.id);
        let run = self.new_run(id, key, &trigger, item);
        match store.start_run(&run).map_err(skipped)? {
            RunStart::Existing(_) => Err(NowRefusal::Busy),
            RunStart::Started(run) => {
                let id = run.id.clone();
                if self.launch(&instance, &trigger, recipe, run, items, (now, generation)) {
                    self.clear_hold(&trigger.id);
                    Ok(id)
                } else {
                    self.record_hold(&trigger.id, now, Why::Lease, None);
                    Err(NowRefusal::Skipped(Why::Lease))
                }
            }
        }
    }
}
