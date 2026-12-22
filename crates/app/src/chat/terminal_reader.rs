use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use notchling_engine::terminal::{Pty, ReadOutcome, TerminalScreen};

const WAIT: Duration = Duration::from_millis(200);
const JUDGING_WAIT: Duration = Duration::from_millis(30);

fn locked(screen: &Mutex<TerminalScreen>) -> MutexGuard<'_, TerminalScreen> {
    screen.lock().unwrap_or_else(|e| e.into_inner())
}

fn settle(screen: &Mutex<TerminalScreen>, dirty: &AtomicBool, quiet: bool) -> Duration {
    let mut screen = locked(screen);
    if screen.settle(Instant::now(), quiet) {
        dirty.store(true, Ordering::Relaxed);
    }
    if screen.unjudged() {
        JUDGING_WAIT
    } else {
        WAIT
    }
}

pub fn key_shows_live(screen: &Mutex<TerminalScreen>, dirty: &AtomicBool) -> bool {
    let shown = locked(screen).show_live();
    if shown {
        dirty.store(true, Ordering::Relaxed);
    }
    shown
}

pub fn spawn(
    pty: Arc<Pty>,
    screen: Arc<Mutex<TerminalScreen>>,
    stop: Arc<AtomicBool>,
    ended: Arc<AtomicBool>,
    dirty: Arc<AtomicBool>,
) {
    std::thread::spawn(move || {
        let mut buf = vec![0u8; 16 * 1024];
        let mut quiet = false;
        while !stop.load(Ordering::Relaxed) {
            let wait = settle(&screen, &dirty, quiet);
            match pty.read_timeout(&mut buf, wait) {
                Ok(ReadOutcome::Data(n)) => {
                    quiet = false;
                    let replies = {
                        let mut screen = locked(&screen);
                        screen.feed(&buf[..n]);
                        screen.take_replies()
                    };
                    if !replies.is_empty() {
                        let _ = pty.write_all_timeout(&replies, Duration::from_secs(1));
                    }
                    dirty.store(true, Ordering::Relaxed);
                }
                Ok(ReadOutcome::Timeout) => quiet = true,
                Ok(ReadOutcome::Closed) | Err(_) => break,
            }
        }
        settle(&screen, &dirty, true);
        ended.store(true, Ordering::Relaxed);
        dirty.store(true, Ordering::Relaxed);
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn held() -> Mutex<TerminalScreen> {
        let mut screen = TerminalScreen::new(4, 20);
        screen.hold_foreign_frames();
        screen.feed(b"\x1b[?25l\x1b[2J\x1b[Hours\x1b[?25h\x1b[?25l\x1b[2J\x1b[Hask\x1b[90Gfar");
        Mutex::new(screen)
    }

    #[test]
    fn the_first_key_behind_a_held_frame_only_shows_what_is_there() {
        let (screen, dirty) = (held(), AtomicBool::new(false));
        assert_eq!(locked(&screen).lines()[0], "ours");
        assert!(key_shows_live(&screen, &dirty));
        assert!(dirty.load(Ordering::Relaxed));
        assert!(locked(&screen).lines()[0].starts_with("ask"));
        assert!(!key_shows_live(&screen, &dirty), "the next key is sent");
    }

    #[test]
    fn a_frame_being_judged_is_looked_at_sooner() {
        let mut screen = TerminalScreen::new(4, 20);
        screen.hold_foreign_frames();
        screen.feed(b"\x1b[?25l\x1b[2J\x1b[Hmenu");
        let (screen, dirty) = (Mutex::new(screen), AtomicBool::new(false));
        assert_eq!(settle(&screen, &dirty, false), JUDGING_WAIT);
        assert!(!dirty.load(Ordering::Relaxed));
        assert_eq!(settle(&screen, &dirty, true), WAIT);
        assert!(dirty.load(Ordering::Relaxed));
    }
}
