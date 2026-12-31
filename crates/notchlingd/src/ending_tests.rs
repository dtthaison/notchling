#[cfg(unix)]
use super::another_daemon_holds;
use super::daemon::DaemonError;
use super::{ending, rest_until_it_may_end, service, Clocks, Ending, Rested};
#[cfg(unix)]
use crate::layout::Layout;
#[cfg(unix)]
use notchling_local_api::lock::{lock_path_for, InstanceLock};
use notchling_local_api::restarts::{last_end, Restarts, MOST, WITHIN_MS};
use notchling_platform::paths::Os;
use std::cell::Cell;
use std::ffi::OsStr;
use std::io;
use std::path::{Path, PathBuf};
use std::time::Duration;

const SERVICE: Option<&str> = Some(service::LABEL);
const NOW: i64 = 1_800_000_000_000;
const STEP_MS: i64 = 1_000;

fn ends(ran: Result<(), DaemonError>, service: Option<&str>, asked: bool) -> Ending {
    ending(&ran, service.map(OsStr::new), asked)
}

fn nobody() -> Result<(), DaemonError> {
    Err(DaemonError::ServedNobody)
}

fn deaf() -> Result<(), DaemonError> {
    Err(DaemonError::HeardNobody(io::Error::other("no listener")))
}

#[test]
fn a_service_that_served_nobody_ends_the_way_its_launchd_file_starts_it_again() {
    let spec = service::ServiceSpec {
        binary: "/b/notchling".into(),
        log: "/l/log".into(),
    };
    let file = service::render(Os::Mac, &spec);
    assert!(file.contains("<key>Crashed</key>\n\t\t<true/>"), "{file}");
    for ran in [nobody, deaf] {
        assert_eq!(ends(ran(), SERVICE, false), Ending::Crash);
        for other in [None, Some("0"), Some("application.dev.notchling.app.1.2")] {
            assert_eq!(ends(ran(), other, false), Ending::Exit(1), "{other:?}");
        }
    }
}

#[test]
fn a_stop_the_user_asked_for_and_a_setup_error_never_end_as_a_crash() {
    let taken = || Err(DaemonError::AlreadyRunning("/s".into()));
    let broken = || Err(DaemonError::Io(io::Error::other("no folder")));
    for service in [None, SERVICE] {
        assert_eq!(ends(Ok(()), service, true), Ending::Exit(0));
        assert_eq!(ends(nobody(), service, true), Ending::Exit(0));
        assert_eq!(ends(deaf(), service, true), Ending::Exit(0));
        assert_eq!(ends(taken(), service, false), Ending::Exit(0));
        assert_eq!(ends(broken(), service, false), Ending::Exit(1));
    }
}

struct Dir(PathBuf);

impl Dir {
    fn full(tag: &str) -> (Dir, PathBuf) {
        let name = format!("nl-ending-{tag}-{}", std::process::id());
        let path = std::env::temp_dir().join(name);
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir_all(&path).unwrap();
        let socket = path.join("a.sock");
        for n in 0..MOST {
            let at = NOW + i64::try_from(n).unwrap() * STEP_MS;
            assert!(Restarts::beside(&socket).may_end(at, Duration::ZERO));
        }
        (Dir(path), socket)
    }
}

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn rested(socket: &Path, asked: impl Fn(i64) -> bool) -> i64 {
    let (until, how) = rested_beside(socket, asked, |_| false);
    assert_eq!(how, Rested::Over);
    until
}

fn rested_beside(
    socket: &Path,
    asked: impl Fn(i64) -> bool,
    taken: impl Fn(i64) -> bool,
) -> (i64, Rested) {
    let now = Cell::new(NOW + 10 * STEP_MS);
    let clocks = Clocks {
        now: &|| now.get(),
        up: &|| Duration::ZERO,
        asked: &|| asked(now.get()),
        taken: &|| taken(now.get()),
        rest: &|| now.set(now.get() + STEP_MS),
    };
    let how = rest_until_it_may_end(&mut Restarts::beside(socket), &clocks);
    (now.get(), how)
}

#[test]
fn a_service_that_lost_its_listener_at_the_limit_starts_again_when_the_limit_lets_it() {
    let (_dir, socket) = Dir::full("rests");
    assert_eq!(rested(&socket, |_| false), NOW + WITHIN_MS);
    assert_eq!(last_end(&socket), Some(NOW + WITHIN_MS), "and it counts");
}

#[test]
fn a_stop_ends_the_rest_at_once_and_counts_for_nothing() {
    let (_dir, socket) = Dir::full("asked");
    let before = last_end(&socket);
    let stop = NOW + 20 * STEP_MS;
    assert_eq!(rested(&socket, |now| now >= stop), stop);
    assert_eq!(last_end(&socket), before);
}

#[test]
fn a_rest_ends_and_counts_for_nothing_once_another_daemon_holds_the_lock() {
    let (_dir, socket) = Dir::full("taken");
    let before = last_end(&socket);
    let came = NOW + 20 * STEP_MS;
    let (until, how) = rested_beside(&socket, |_| false, |now| now >= came);
    assert_eq!((until, how), (came, Rested::Taken));
    assert_eq!(last_end(&socket), before);
    let late = NOW + WITHIN_MS;
    let (until, how) = rested_beside(&socket, |_| false, |now| now >= late);
    assert_eq!((until, how), (late, Rested::Taken), "nor when it may end");
    assert_eq!(last_end(&socket), before);
}

#[cfg(unix)]
fn soon<T>(what: &str, got: impl Fn() -> Option<T>) -> T {
    let began = std::time::Instant::now();
    loop {
        if let Some(got) = got() {
            return got;
        }
        assert!(began.elapsed() < Duration::from_secs(10), "{what}");
        std::thread::yield_now();
    }
}

#[cfg(unix)]
#[test]
fn another_daemon_is_seen_by_the_lock_it_holds_and_not_by_what_an_old_one_left() {
    let (dir, _) = Dir::full("locks");
    let (home, data) = (dir.0.join("home"), dir.0.join("data"));
    std::fs::create_dir_all(&data).unwrap();
    let own = |socket: Option<&Path>| {
        Layout::resolve(socket, None, || Some((home.clone(), data.clone()))).unwrap()
    };
    let usual = own(None);
    let elsewhere = own(Some(&dir.0.join("b.sock")));
    let take = |lock: &Path| {
        let free = || InstanceLock::try_acquire(lock).unwrap();
        soon("the lock is free", free)
    };
    let none = |layout: &Layout, what: &str| {
        soon(what, || (!another_daemon_holds(layout)).then_some(()));
    };
    for layout in [&usual, &elsewhere] {
        none(layout, "nobody ran");
        std::fs::write(&layout.socket, b"").unwrap();
        none(layout, "a daemon that is gone left its socket");
        let lock = take(&lock_path_for(&layout.socket));
        assert!(another_daemon_holds(layout));
        std::fs::remove_file(&layout.socket).unwrap();
        none(layout, "it only starts or ends");
        drop(lock);
    }
    let _lock = take(&elsewhere.data_lock().unwrap());
    assert!(
        another_daemon_holds(&elsewhere),
        "over the same data folder"
    );
}
