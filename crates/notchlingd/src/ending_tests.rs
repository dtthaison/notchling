use super::daemon::DaemonError;
use super::{ending, service, Ending};
use notchling_platform::paths::Os;
use std::ffi::OsStr;
use std::io;

const SERVICE: Option<&str> = Some(service::LABEL);

fn ends(ran: Result<(), DaemonError>, service: Option<&str>, asked: bool) -> Ending {
    ending(&ran, service.map(OsStr::new), asked)
}

#[test]
fn a_service_that_served_nobody_ends_the_way_its_launchd_file_starts_it_again() {
    let spec = service::ServiceSpec {
        binary: "/b/notchling".into(),
        log: "/l/log".into(),
    };
    let file = service::render(Os::Mac, &spec);
    assert!(file.contains("<key>Crashed</key>\n\t\t<true/>"), "{file}");
    let nobody = || Err(DaemonError::ServedNobody);
    assert_eq!(ends(nobody(), SERVICE, false), Ending::Crash);
    for other in [None, Some("0"), Some("application.dev.notchling.app.1.2")] {
        assert_eq!(ends(nobody(), other, false), Ending::Exit(1), "{other:?}");
    }
}

#[test]
fn a_stop_the_user_asked_for_and_a_setup_error_never_end_as_a_crash() {
    let taken = || Err(DaemonError::AlreadyRunning("/s".into()));
    let broken = || Err(DaemonError::Io(io::Error::other("no folder")));
    for service in [None, SERVICE] {
        assert_eq!(ends(Ok(()), service, true), Ending::Exit(0));
        let nobody = Err(DaemonError::ServedNobody);
        assert_eq!(ends(nobody, service, true), Ending::Exit(0));
        assert_eq!(ends(taken(), service, false), Ending::Exit(0));
        assert_eq!(ends(broken(), service, false), Ending::Exit(1));
    }
}
