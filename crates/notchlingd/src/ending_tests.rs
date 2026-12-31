use super::daemon::DaemonError;
use super::{ending, rest_until_it_may_end, service, Clocks, Ending};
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
    let now = Cell::new(NOW + 10 * STEP_MS);
    let clocks = Clocks {
        now: &|| now.get(),
        up: &|| Duration::ZERO,
        asked: &|| asked(now.get()),
        rest: &|| now.set(now.get() + STEP_MS),
    };
    rest_until_it_may_end(&mut Restarts::beside(socket), &clocks);
    now.get()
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
