use notchling_platform::files::write_private_no_follow;
use std::io;
use std::path::{Path, PathBuf};
use std::time::Duration;

pub const MOST: usize = 3;
pub const WITHIN_MS: i64 = 600_000;
const NAME: &str = "served-nobody.json";
const ALONE: Duration = Duration::from_secs(200);
const TRY_AGAIN_MS: i64 = 5_000;

pub struct Restarts {
    file: PathBuf,
    at_start: Vec<i64>,
    held: Option<(i64, i64)>,
    unwritten: Option<i64>,
}

fn file_beside(socket: &Path) -> PathBuf {
    socket.with_file_name(NAME)
}

fn read(file: &Path) -> io::Result<Vec<i64>> {
    match std::fs::read(file) {
        Ok(text) => Ok(serde_json::from_slice(&text).unwrap_or_default()),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(Vec::new()),
        Err(e) => Err(e),
    }
}

pub fn last_end(socket: &Path) -> Option<i64> {
    read(&file_beside(socket)).ok()?.into_iter().max()
}

fn recent(ends: Vec<i64>, now: i64) -> Vec<i64> {
    let fresh = |at: &i64| (0..WITHIN_MS).contains(&now.saturating_sub(*at));
    ends.into_iter().filter(fresh).collect()
}

fn out_of_descriptors(error: &notchling_platform::Error) -> bool {
    #[cfg(unix)]
    if let notchling_platform::Error::Io(e) = error {
        return matches!(e.raw_os_error(), Some(libc::EMFILE) | Some(libc::ENFILE));
    }
    let _ = error;
    false
}

impl Restarts {
    pub fn beside(socket: &Path) -> Restarts {
        let file = file_beside(socket);
        Restarts {
            at_start: read(&file).unwrap_or_default(),
            file,
            held: None,
            unwritten: None,
        }
    }

    fn known(&self, now: i64) -> Vec<i64> {
        recent(read(&self.file).unwrap_or(self.at_start.clone()), now)
    }

    pub fn may_end(&mut self, now: i64, up: Duration) -> bool {
        if self
            .held
            .is_some_and(|(from, until)| (from..until).contains(&now))
        {
            return false;
        }
        self.held = None;
        let mut ends = self.known(now);
        if ends.len() >= MOST {
            let oldest = ends.iter().min().copied().unwrap_or(now);
            self.held = Some((now, oldest.saturating_add(WITHIN_MS)));
            return false;
        }
        ends.push(now);
        let Err(e) = self.write(&ends) else {
            return true;
        };
        if up >= ALONE || out_of_descriptors(&e) {
            self.unwritten = Some(now);
            return true;
        }
        self.held = Some((now, now.saturating_add(TRY_AGAIN_MS)));
        false
    }

    pub fn ended(&mut self) {
        if let Some(at) = self.unwritten.take() {
            let mut ends = self.known(at);
            ends.push(at);
            let _ = self.write(&ends);
        }
    }

    fn write(&self, ends: &[i64]) -> notchling_platform::Result<()> {
        let text = serde_json::to_vec(ends).map_err(io::Error::from)?;
        write_private_no_follow(&self.file, &text)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: i64 = 1_800_000_000_000;
    const SOON: Duration = Duration::from_secs(3);

    struct Dir(PathBuf);

    impl Dir {
        fn new(tag: &str) -> Dir {
            let name = format!("nl-restarts-{tag}-{}", std::process::id());
            let path = std::env::temp_dir().join(name);
            let _ = std::fs::remove_dir_all(&path);
            std::fs::create_dir_all(&path).unwrap();
            Dir(path)
        }
    }

    impl Drop for Dir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    impl Dir {
        fn socket(&self) -> PathBuf {
            self.0.join("a.sock")
        }
    }

    fn ends(dir: &Dir, now: i64) -> bool {
        Restarts::beside(&dir.socket()).may_end(now, SOON)
    }

    #[test]
    fn three_ends_in_ten_minutes_and_the_fourth_waits_for_the_first_to_pass() {
        let dir = Dir::new("three");
        assert_eq!(last_end(&dir.socket()), None);
        for n in 0..3 {
            assert!(ends(&dir, NOW + n * 1_000), "end {n}");
        }
        assert_eq!(last_end(&dir.socket()), Some(NOW + 2_000));
        let mut fourth = Restarts::beside(&dir.socket());
        assert!(!fourth.may_end(NOW + 4_000, SOON));
        assert!(!fourth.may_end(NOW + WITHIN_MS - 1, SOON));
        assert!(fourth.may_end(NOW + WITHIN_MS, SOON));
        assert!(
            !ends(&dir, NOW + WITHIN_MS + 500),
            "two of the first are left"
        );
    }

    #[test]
    fn a_clock_set_back_holds_no_daemon_and_a_broken_file_counts_as_none() {
        let dir = Dir::new("clock");
        for n in 0..3 {
            assert!(ends(&dir, NOW + n));
        }
        let mut held = Restarts::beside(&dir.socket());
        assert!(!held.may_end(NOW + 10, SOON));
        assert!(held.may_end(NOW - 86_400_000, SOON));
        std::fs::write(dir.0.join(NAME), b"[1, ").unwrap();
        assert!(ends(&dir, NOW));
        assert_eq!(std::fs::read(dir.0.join(NAME)).unwrap(), b"[1800000000000]");
    }

    #[cfg(unix)]
    const CHILD: &str = "NL_RESTARTS_CHILD";

    #[cfg(unix)]
    fn in_its_own_process(test: &str) -> bool {
        if std::env::var_os(CHILD).is_some() {
            return false;
        }
        let done = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", &format!("restarts::tests::{test}")])
            .args(["--nocapture", "--test-threads=1"])
            .env(CHILD, "1")
            .status()
            .unwrap();
        assert!(done.success(), "{test}: {done:?}");
        true
    }

    #[cfg(unix)]
    fn out_of_its_own() -> Vec<std::fs::File> {
        let few = libc::rlimit {
            rlim_cur: 64,
            rlim_max: 64,
        };
        assert_eq!(unsafe { libc::setrlimit(libc::RLIMIT_NOFILE, &few) }, 0);
        let me = std::env::current_exe().unwrap();
        let mut held = Vec::new();
        loop {
            match std::fs::File::open(&me) {
                Ok(file) => held.push(file),
                Err(e) => {
                    assert_eq!(e.raw_os_error(), Some(libc::EMFILE));
                    return held;
                }
            }
        }
    }

    #[cfg(unix)]
    fn kept(dir: &Dir) -> Vec<i64> {
        serde_json::from_slice(&std::fs::read(dir.0.join(NAME)).unwrap()).unwrap()
    }

    #[cfg(unix)]
    #[test]
    fn a_daemon_out_of_descriptors_still_counts_the_ends_before_it() {
        if in_its_own_process("a_daemon_out_of_descriptors_still_counts_the_ends_before_it") {
            return;
        }
        let dir = Dir::new("leak");
        for n in 0..3 {
            let mut leaking = Restarts::beside(&dir.socket());
            let held = out_of_its_own();
            assert!(leaking.may_end(NOW + n, SOON), "end {n}");
            drop(held);
            leaking.ended();
            assert_eq!(kept(&dir).len() as i64, n + 1, "none is written over");
        }
        let mut fourth = Restarts::beside(&dir.socket());
        let held = out_of_its_own();
        assert!(!fourth.may_end(NOW + 4, SOON), "the limit holds unread too");
        drop(held);
        fourth.ended();
        assert_eq!(kept(&dir), [NOW, NOW + 1, NOW + 2]);
    }

    #[test]
    fn an_end_told_late_is_added_to_what_the_file_says_by_then() {
        let dir = Dir::new("late");
        let missing = dir.0.join("missing");
        let mut late = Restarts::beside(&missing.join("a.sock"));
        assert!(late.may_end(NOW + 2, ALONE));
        std::fs::create_dir_all(&missing).unwrap();
        let before = serde_json::to_vec(&[NOW, NOW + 1]).unwrap();
        std::fs::write(missing.join(NAME), before).unwrap();
        late.ended();
        let now: Vec<i64> =
            serde_json::from_slice(&std::fs::read(missing.join(NAME)).unwrap()).unwrap();
        assert_eq!(now, [NOW, NOW + 1, NOW + 2]);
    }

    #[test]
    fn a_count_that_cannot_be_kept_lets_a_daemon_end_only_after_a_while() {
        let dir = Dir::new("unwritable");
        let mut nowhere = Restarts::beside(&dir.0.join("missing/a.sock"));
        assert!(!nowhere.may_end(NOW, SOON));
        assert!(!nowhere.may_end(NOW + 100, ALONE), "tried again later");
        assert!(nowhere.may_end(NOW + TRY_AGAIN_MS, ALONE));
        std::fs::create_dir_all(dir.0.join("missing")).unwrap();
        nowhere.ended();
        assert!(dir.0.join("missing").join(NAME).exists());
    }
}
