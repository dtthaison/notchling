use super::*;
use crate::bots_bind::run_holding;
use crate::bots_recipe::{CancelToken, Recipe, RunCtx};
use crate::vault_caller::SystemProcesses;
use notchling_local_api::AgentIdentity;
use std::sync::mpsc::{channel, Sender};

struct Binder {
    bound: Mutex<Sender<()>>,
    session: String,
}

impl Recipe for Binder {
    fn name(&self) -> &str {
        "binder"
    }

    fn item(&self, _trigger: &Trigger) -> Option<String> {
        Some("w1".to_string())
    }

    fn run(&self, ctx: RunCtx, cancel: CancelToken) -> RecipeOutcome {
        ctx.bind(&self.session, "claude", None);
        let _ = self.bound.lock().expect("sender").send(());
        cancel.wait(Duration::from_secs(30));
        RecipeOutcome::Failed
    }
}

fn who(session: &str) -> AgentIdentity {
    AgentIdentity {
        session: Some(session.to_string()),
        verified: true,
        tool: notchling_events::kinds::choices::AgentTool::Claude,
        ..AgentIdentity::shell()
    }
}

fn holds(r: &Rig, session: &str) -> bool {
    run_holding(
        &*r.dispatcher,
        &SystemProcesses,
        &r.store,
        &who(session),
        None,
        "w1",
        r.clock.now_ms(),
    )
    .is_some()
}

fn started() -> (Rig, std::sync::mpsc::Receiver<()>) {
    let (tx, rx) = channel();
    let recipe = Arc::new(Binder {
        bound: Mutex::new(tx),
        session: "own".to_string(),
    });
    let r = rig(Recipes::new().with(recipe));
    set_up(&r, &[one_off("t1", "p", "binder", HOUR)]);
    r.store.insert_item(&item("w1")).expect("item");
    assert_eq!(r.dispatcher.tick().fired, 1);
    rx.recv_timeout(WAIT).expect("the recipe bound its session");
    (r, rx)
}

#[test]
fn a_run_binds_its_session_and_only_that_session_holds_the_item() {
    let (r, _rx) = started();
    let run = runs_of(&r, "t1").remove(0);
    assert!(holds(&r, "own"));
    assert!(!holds(&r, "sibling"));
    let rows = r.store.run_sessions(&run.id).expect("rows");
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].session, "own");
    assert_eq!(rows[0].tool, "claude");
    r.dispatcher.close();
}

#[test]
fn the_binding_ends_with_the_run_and_the_rows_alone_never_pass() {
    let (r, _rx) = started();
    let run = runs_of(&r, "t1").remove(0);
    r.dispatcher.stop_all();
    assert!(r.dispatcher.wait_idle(WAIT));
    assert!(!holds(&r, "own"));
    assert_eq!(r.store.run_sessions(&run.id).expect("rows").len(), 1);
    r.store
        .acquire("w1", &run.id, r.clock.now_ms(), 600_000)
        .expect("a lease row is back");
    assert!(!holds(&r, "own"));
}

#[test]
fn an_expired_lease_ends_the_hold_while_the_run_is_still_live() {
    let (r, _rx) = started();
    assert!(holds(&r, "own"));
    r.clock.advance(11 * 60_000);
    assert!(!holds(&r, "own"));
    r.dispatcher.close();
}

#[test]
fn a_lost_heartbeat_cancels_the_run() {
    let (r, _rx) = started();
    let run = runs_of(&r, "t1").remove(0);
    assert!(r.store.release("w1", &run.id).expect("release"));
    r.clock.advance(61_000);
    r.dispatcher.tick();
    assert!(r.dispatcher.wait_idle(WAIT));
    assert_eq!(r.dispatcher.live_runs(), 0);
    let ended = r.store.get_run(&run.id).expect("get").expect("run");
    assert_eq!(ended.outcome, Some(Outcome::Failed));
}

#[test]
fn a_heartbeat_taken_over_by_another_holder_cancels_the_run() {
    let (r, _rx) = started();
    let run = runs_of(&r, "t1").remove(0);
    r.clock.advance(11 * 60_000);
    r.store
        .acquire("w1", "other", r.clock.now_ms(), 600_000)
        .expect("taken over");
    r.clock.advance(61_000);
    r.dispatcher.tick();
    assert!(r.dispatcher.wait_idle(WAIT));
    let ended = r.store.get_run(&run.id).expect("get").expect("run");
    assert_eq!(ended.outcome, Some(Outcome::Failed));
}
