use std::sync::Mutex;

static TURN: Mutex<(Option<std::thread::ThreadId>, usize)> = Mutex::new((None, 0));
static TURN_FREE: std::sync::Condvar = std::sync::Condvar::new();

pub(crate) struct SlotsTurn;

pub(crate) fn slots_turn() -> SlotsTurn {
    let me = std::thread::current().id();
    let mut turn = TURN.lock().unwrap_or_else(|e| e.into_inner());
    while turn.0.is_some_and(|owner| owner != me) {
        turn = TURN_FREE.wait(turn).unwrap_or_else(|e| e.into_inner());
    }
    *turn = (Some(me), turn.1 + 1);
    SlotsTurn
}

impl Drop for SlotsTurn {
    fn drop(&mut self) {
        let mut turn = TURN.lock().unwrap_or_else(|e| e.into_inner());
        turn.1 -= 1;
        if turn.1 == 0 {
            turn.0 = None;
            TURN_FREE.notify_all();
        }
    }
}
