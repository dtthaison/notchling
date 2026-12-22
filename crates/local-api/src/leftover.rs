use std::ffi::OsStr;
use std::path::{Path, PathBuf};

use crate::client::connect_raw;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Seen {
    pub uid: u32,
    pub pid: u32,
    pub generation: Option<u64>,
    pub serves_socket: bool,
    pub exe: Option<PathBuf>,
    pub exe_gone: bool,
    pub saved: Option<PathBuf>,
}

impl Seen {
    pub fn program(&self) -> Option<&Path> {
        self.exe.as_deref().or(self.saved.as_deref())
    }
}

pub fn leftover(seen: &Seen, my_uid: u32) -> bool {
    seen.uid == my_uid
        && seen.pid > 1
        && seen.serves_socket
        && seen.exe.is_none()
        && seen.exe_gone
        && seen.saved.as_deref().is_some_and(bundled_daemon)
}

fn bundled_daemon(path: &Path) -> bool {
    let wanted = ["notchling", "MacOS", "Contents", "Notchling.app"];
    let mut parts = path.components().rev().map(|c| c.as_os_str());
    path.has_root() && wanted.iter().all(|w| parts.next() == Some(OsStr::new(w)))
}

pub fn look(socket: &Path) -> Option<Seen> {
    let stream = connect_raw(socket).ok()?;
    let peer = crate::transport::peer(&stream).ok()?;
    Some(Seen {
        uid: peer.uid,
        pid: peer.pid,
        generation: peer.generation,
        serves_socket: true,
        exe_gone: crate::peer::exe_gone(peer.pid),
        saved: crate::peer::saved_exec_path(peer.pid),
        exe: peer.exe,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const BUNDLED: &str = "/Applications/Notchling.app/Contents/MacOS/notchling";

    fn left() -> Seen {
        Seen {
            uid: 501,
            pid: 4242,
            generation: Some(1),
            serves_socket: true,
            exe: None,
            exe_gone: true,
            saved: Some(PathBuf::from(BUNDLED)),
        }
    }

    #[test]
    fn a_deleted_daemon_of_this_user_on_this_socket_is_a_leftover() {
        assert!(leftover(&left(), 501));
    }

    #[test]
    fn another_users_process_is_not() {
        assert!(!leftover(&left(), 502));
    }

    #[test]
    fn a_process_that_does_not_serve_the_socket_is_not() {
        let seen = Seen {
            serves_socket: false,
            ..left()
        };
        assert!(!leftover(&seen, 501));
    }

    #[test]
    fn a_daemon_whose_binary_still_exists_is_not() {
        let named = Seen {
            exe: Some(PathBuf::from(BUNDLED)),
            ..left()
        };
        assert!(!leftover(&named, 501));
        let unknown = Seen {
            exe_gone: false,
            ..left()
        };
        assert!(!leftover(&unknown, 501));
    }

    #[test]
    fn only_a_notchling_inside_a_notchling_bundle_is() {
        for path in [
            None,
            Some("/repo/target/debug/notchling"),
            Some("/Applications/Other.app/Contents/MacOS/notchling"),
            Some("/Applications/Notchling.app/Contents/Helpers/notchling"),
            Some("/Applications/Notchling.app/Contents/MacOS/notchling-app"),
            Some("Notchling.app/Contents/MacOS/notchling"),
        ] {
            let seen = Seen {
                saved: path.map(PathBuf::from),
                ..left()
            };
            assert!(!leftover(&seen, 501), "{path:?}");
        }
    }

    #[test]
    fn the_first_processes_are_never_one() {
        for pid in [0, 1] {
            assert!(!leftover(&Seen { pid, ..left() }, 501));
        }
    }
}
