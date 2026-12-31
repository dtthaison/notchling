use super::*;
use crate::bots_recipe::{CancelToken, Recipe, RunCtx};
use std::sync::mpsc::{channel, Receiver};
use std::sync::Mutex;

struct Slow {
    started: Mutex<u32>,
    go_on: Mutex<Receiver<()>>,
}

impl Recipe for Slow {
    fn name(&self) -> &str {
        templates::BUILD_BUG_RECIPE
    }

    fn run(&self, _ctx: RunCtx, _cancel: CancelToken) -> RecipeOutcome {
        *self.started.lock().unwrap() += 1;
        let _ = self.go_on.lock().unwrap().recv_timeout(WAIT);
        RecipeOutcome::Failed
    }
}

#[test]
fn a_second_run_on_an_item_waits_until_the_stopped_one_is_gone() {
    type Stop = fn(&Arc<Dispatcher>);
    let ways: [Stop; 3] = [
        |d| assert!(d.stop_item("w-1")),
        |d| assert_eq!(d.stop_project("p"), 1),
        |d| {
            d.switched(false);
            d.switched(true);
        },
    ];
    for (n, stop) in ways.iter().enumerate() {
        let (go_on, wait) = channel();
        let slow = Arc::new(Slow {
            started: Mutex::new(0),
            go_on: Mutex::new(wait),
        });
        let (store, dispatcher) = assemble(Recipes::new().with(slow.clone()), false);
        let mut item = WorkItem::new("w-1", "p", "bug", "Fix it", 1);
        item.state = State::Building;
        item.organization = "personal".to_string();
        store.insert_item(&item).unwrap();
        let powers = default_powers(writer_pick(), step_up_pick());
        store
            .set_grant_powers("builder", "p", "c1", &powers, 1)
            .unwrap();
        assert_eq!(dispatcher.tick().fired, 1, "{n}");
        stop(&dispatcher);
        assert_eq!(dispatcher.live_runs(), 0, "{n}");
        assert_eq!(dispatcher.tick().fired, 0, "{n}");

        go_on.send(()).unwrap();
        assert!(dispatcher.wait_idle(WAIT), "{n}");
        assert_eq!(*slow.started.lock().unwrap(), 1, "{n}");
        assert_eq!(dispatcher.tick().fired, 1, "{n}");
        go_on.send(()).unwrap();
        assert!(dispatcher.wait_idle(WAIT), "{n}");
        assert_eq!(*slow.started.lock().unwrap(), 2, "{n}");
    }
}
