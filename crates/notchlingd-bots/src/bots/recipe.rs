use crate::bots_bind::{note_binding, Binding, Bindings};
use crate::bots_dispatch::Why;
use crate::bots_ports::Clock;
use notchling_engine::inbox::clean_reason;
use notchling_work::bots::{BotStore, Instance, LeaseError, Run, Trigger};
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::time::Duration;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RecipeOutcome {
    Pass,
    Issues,
    Blocked,
    LimitHit { resets_at: i64 },
    Failed,
    Offline,
}

#[derive(Clone)]
pub struct CancelToken {
    flag: Arc<AtomicBool>,
    wake: Arc<Mutex<Vec<Sender<()>>>>,
}

impl Default for CancelToken {
    fn default() -> Self {
        CancelToken::new()
    }
}

impl CancelToken {
    pub fn new() -> CancelToken {
        CancelToken {
            flag: Arc::new(AtomicBool::new(false)),
            wake: Arc::new(Mutex::new(Vec::new())),
        }
    }

    pub fn is_cancelled(&self) -> bool {
        self.flag.load(Ordering::SeqCst)
    }

    pub fn cancel(&self) {
        self.flag.store(true, Ordering::SeqCst);
        let waiting = std::mem::take(&mut *self.wake.lock().unwrap_or_else(|e| e.into_inner()));
        for tx in waiting {
            let _ = tx.send(());
        }
    }

    pub fn wait(&self, up_to: Duration) -> bool {
        let rx: Receiver<()> = {
            let (tx, rx) = channel();
            let mut wake = self.wake.lock().unwrap_or_else(|e| e.into_inner());
            if self.is_cancelled() {
                return true;
            }
            wake.push(tx);
            rx
        };
        match rx.recv_timeout(up_to) {
            Ok(()) | Err(RecvTimeoutError::Disconnected) => true,
            Err(RecvTimeoutError::Timeout) => self.is_cancelled(),
        }
    }
}

pub struct RunCtx {
    pub run: Run,
    pub trigger: Trigger,
    pub instance: Instance,
    pub store: Arc<BotStore>,
    pub clock: Arc<dyn Clock>,
    pub(crate) held: Arc<Mutex<Vec<String>>>,
    pub(crate) bound: Bindings,
}

pub const LEASE_TTL_MS: i64 = 10 * 60_000;

pub(crate) fn told(why: &str) -> Option<String> {
    clean_reason(&crate::search_redact::mask(why))
}

impl RunCtx {
    pub fn keep_reason(&self, why: &str) {
        if let Some(note) = told(why) {
            let _ = self.store.set_run_note(&self.run.id, &note);
        }
    }

    pub fn failed(&self, why: &str) -> RecipeOutcome {
        self.keep_reason(why);
        RecipeOutcome::Failed
    }

    pub fn items(&self) -> Vec<String> {
        self.held.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    pub fn bind(&self, session: &str, tool: &str, pid: Option<u32>) -> bool {
        let started = pid.and_then(crate::process_facts::start_time);
        note_binding(
            &self.bound,
            &self.store,
            &self.run.id,
            Binding {
                session: session.to_string(),
                tool: tool.to_string(),
                pid,
                started,
            },
            self.clock.now_ms(),
        )
    }

    pub fn claim(&self, item: &str) -> Result<(), LeaseError> {
        self.store
            .acquire(item, &self.run.id, self.clock.now_ms(), LEASE_TTL_MS)?;
        let mut held = self.held.lock().unwrap_or_else(|e| e.into_inner());
        if !held.iter().any(|h| h == item) {
            held.push(item.to_string());
        }
        Ok(())
    }

    pub fn release(&self, item: &str) {
        let _ = self.store.release(item, &self.run.id);
        self.held
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .retain(|h| h != item);
    }
}

pub type ReviewWait = Result<(), (Why, String)>;

pub trait Recipe: Send + Sync {
    fn name(&self) -> &str;

    fn tool(&self) -> String {
        "claude".to_string()
    }

    fn model(&self) -> &str {
        ""
    }

    fn target(&self) -> (String, String) {
        (self.tool(), self.model().to_string())
    }

    fn delegated(&self) -> bool {
        false
    }

    fn refusals(&self) -> Option<String> {
        None
    }

    fn item(&self, _trigger: &Trigger) -> Option<String> {
        None
    }

    fn review_wait(&self, _store: &BotStore, _item: &str, _now: i64) -> Option<ReviewWait> {
        None
    }

    fn run(&self, ctx: RunCtx, cancel: CancelToken) -> RecipeOutcome;
}

#[derive(Default)]
pub struct Recipes {
    by_name: HashMap<String, Arc<dyn Recipe>>,
}

impl Recipes {
    pub fn new() -> Recipes {
        Recipes::default()
    }

    pub fn with(mut self, recipe: Arc<dyn Recipe>) -> Recipes {
        self.by_name.insert(recipe.name().to_string(), recipe);
        self
    }

    pub fn get(&self, name: &str) -> Option<Arc<dyn Recipe>> {
        self.by_name.get(name).cloned()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Script {
    Finish(RecipeOutcome),
    UntilCancelled,
}

pub struct FakeRecipe {
    name: String,
    tool: String,
    item: Option<String>,
    script: Mutex<Vec<Script>>,
    seen: Mutex<Vec<String>>,
}

impl FakeRecipe {
    pub fn new(name: &str, script: Vec<Script>) -> Arc<FakeRecipe> {
        Arc::new(FakeRecipe {
            name: name.to_string(),
            tool: "claude".to_string(),
            item: None,
            script: Mutex::new(script),
            seen: Mutex::new(Vec::new()),
        })
    }

    pub fn on_item(name: &str, item: &str, script: Vec<Script>) -> Arc<FakeRecipe> {
        Arc::new(FakeRecipe {
            name: name.to_string(),
            tool: "claude".to_string(),
            item: Some(item.to_string()),
            script: Mutex::new(script),
            seen: Mutex::new(Vec::new()),
        })
    }

    pub fn runs(&self) -> Vec<String> {
        self.seen.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }
}

impl Recipe for FakeRecipe {
    fn name(&self) -> &str {
        &self.name
    }

    fn tool(&self) -> String {
        self.tool.clone()
    }

    fn item(&self, _trigger: &Trigger) -> Option<String> {
        self.item.clone()
    }

    fn run(&self, ctx: RunCtx, cancel: CancelToken) -> RecipeOutcome {
        self.seen
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push(ctx.run.id.clone());
        let step = {
            let mut script = self.script.lock().unwrap_or_else(|e| e.into_inner());
            if script.is_empty() {
                Script::Finish(RecipeOutcome::Pass)
            } else {
                script.remove(0)
            }
        };
        match step {
            Script::Finish(outcome) => outcome,
            Script::UntilCancelled => {
                cancel.wait(Duration::from_secs(30));
                RecipeOutcome::Failed
            }
        }
    }
}
