use super::away::LeftHere;
use super::{CodexOps, StoreLanes};
use notchling_engine::tools::codex::history::{self, StageError, SyncBack};
use notchling_engine::tools::codex::turn_lane::TurnLanes;
use notchling_engine::tools::codex::writer;
use std::path::PathBuf;
use std::sync::{Arc, Condvar, Mutex, MutexGuard, Weak};
use std::time::{Duration, Instant};

const FIRST_WAIT: Duration = Duration::from_secs(5);
const LONGEST_WAIT: Duration = Duration::from_secs(300);
const MOST_AT_ONCE: usize = 32;
const THREAD: &str = "codex-histories";

#[derive(Default)]
struct Mind {
    working: bool,
    asked: bool,
    closed: bool,
}

#[derive(Default)]
pub(super) struct HomeKeeper {
    mind: Mutex<Mind>,
    told: Condvar,
}

enum Next {
    Again,
    Over,
}

impl HomeKeeper {
    fn mind(&self) -> MutexGuard<'_, Mind> {
        self.mind.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub(super) fn close(&self) {
        self.mind().closed = true;
        self.told.notify_all();
    }

    fn closed(&self) -> bool {
        self.mind().closed
    }

    fn rest(&self, wait: Option<Duration>) -> Next {
        let mut mind = self.mind();
        let until = Instant::now() + wait.unwrap_or_default();
        while !mind.closed && !mind.asked {
            let left = until.saturating_duration_since(Instant::now());
            if left.is_zero() {
                break;
            }
            (mind, _) = self
                .told
                .wait_timeout(mind, left)
                .unwrap_or_else(|e| e.into_inner());
        }
        let again = !mind.closed && (mind.asked || wait.is_some());
        mind.asked = false;
        mind.working = again;
        if again {
            Next::Again
        } else {
            Next::Over
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Brought {
    Home,
    Later,
    Never,
}

impl CodexOps {
    pub fn keep_histories(self: &Arc<Self>) {
        let Some(lanes) = self.store_lanes() else {
            return;
        };
        let ops = Arc::downgrade(self);
        let wake = move || {
            if let Some(ops) = ops.upgrade() {
                ops.look_for_histories();
            }
        };
        lanes.on_put_off(Arc::new(wake.clone()));
        self.acting.watch(Arc::new(move |on| {
            if on {
                wake();
            }
        }));
        self.look_for_histories();
    }

    fn look_for_histories(self: &Arc<Self>) {
        {
            let mut mind = self.home_keeper.mind();
            if mind.closed {
                return;
            }
            if mind.working {
                mind.asked = true;
                self.home_keeper.told.notify_all();
                return;
            }
            mind.working = true;
        }
        let (ops, keeper) = (Arc::downgrade(self), self.home_keeper.clone());
        let started = std::thread::Builder::new()
            .name(THREAD.to_owned())
            .spawn(move || keep(&ops, &keeper));
        if started.is_err() {
            self.home_keeper.mind().working = false;
        }
    }

    pub(super) fn bring_histories_home(&self) -> bool {
        let Some(lanes) = self.store_lanes() else {
            return false;
        };
        let waiting = lanes.settle_starts(None).waiting;
        if !self.acting.is_on() {
            return waiting;
        }
        let (brought, later) = self.bring_left_home(lanes);
        if brought > 0 {
            lanes.away_changed();
        }
        waiting || later
    }

    fn bring_left_home(&self, lanes: &StoreLanes) -> (usize, bool) {
        let (mut brought, mut later) = (0, false);
        for left in lanes.left_here() {
            if self.home_keeper.closed() || !self.acting.is_on() {
                return (brought, false);
            }
            if self.runs.is_running(&left.session) {
                continue;
            }
            if brought == MOST_AT_ONCE {
                return (brought, true);
            }
            match self.bring_history_home(lanes, &left) {
                Brought::Home => {
                    brought += 1;
                    self.sink.changed(&left.session, false);
                }
                Brought::Later => later = true,
                Brought::Never => {}
            }
        }
        (brought, later)
    }

    fn bring_history_home(&self, lanes: &StoreLanes, left: &LeftHere) -> Brought {
        let session = left.session.as_str();
        let Ok(_guard) = self.runs.try_begin_move(session) else {
            return Brought::Later;
        };
        if self.left_running(session) {
            return Brought::Later;
        }
        let Ok(_lock) = writer::lock(&self.setup.codex_home, session) else {
            return Brought::Later;
        };
        let homes = lanes.extra_homes();
        if writer::locked_in_any(homes.iter().map(PathBuf::as_path), session) {
            return Brought::Later;
        }
        match history::bring_home(&self.setup.codex_home, &left.homes, session) {
            Ok(SyncBack::Deferred | SyncBack::Io) => Brought::Later,
            Ok(SyncBack::Conflict) | Err(StageError::Conflict | StageError::Symlink) => {
                Brought::Never
            }
            Ok(_) => Brought::Home,
            Err(_) => Brought::Later,
        }
    }
}

fn keep(ops: &Weak<CodexOps>, keeper: &HomeKeeper) {
    let mut wait = FIRST_WAIT;
    loop {
        let Some(waiting) = ops.upgrade().map(|ops| ops.bring_histories_home()) else {
            return;
        };
        let asked = Instant::now();
        let rest = waiting.then_some(wait);
        if matches!(keeper.rest(rest), Next::Over) {
            return;
        }
        wait = if waiting && asked.elapsed() >= wait {
            (wait * 2).min(LONGEST_WAIT)
        } else {
            FIRST_WAIT
        };
    }
}
