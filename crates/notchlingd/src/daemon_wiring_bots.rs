use crate::bots_loop::BotsLoop;
use crate::bots_recipe::Recipes;
use crate::daemon_wiring::{Ops, Wired};
use crate::late_emit::Events;
use crate::layout::Layout;

pub fn wire(ops: Ops, wired: &Wired, layout: &Layout) -> Ops {
    let events = Events::new(wired.events.clone(), wired.salt.clone());
    let made = BotsLoop::for_daemon(
        layout,
        wired.switches.clone(),
        wired.limits.clone(),
        wired.inbox.clone(),
        events,
        Recipes::new(),
    );
    if let Some(bots) = made {
        let _ = wired.bots.set(bots);
    }
    ops
}
