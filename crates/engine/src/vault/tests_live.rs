use super::exec::{self, Groups, Run, RUNNING};
use super::live::{self, Ending, Streams};
use std::collections::BTreeMap;
use std::io::Read;
use std::os::unix::net::UnixStream;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

const SECRET: &str = "s3cr3t-Value-Of-The-Live-Test-0042";
const MASK: &str = "[secret:gh]";
const CAP: Duration = Duration::from_secs(20);

struct Folder(PathBuf);

impl Folder {
    fn new(tag: &str) -> Folder {
        let path = std::env::temp_dir().join(format!("nl-live-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir_all(&path).unwrap();
        Folder(path)
    }

    fn number(&self, file: &str) -> u32 {
        let mut found = None;
        wait_until("the command never wrote its pid", || {
            let text = std::fs::read_to_string(self.0.join(file)).unwrap_or_default();
            found = text.strip_suffix('\n').and_then(|t| t.parse().ok());
            found.is_some()
        });
        found.unwrap()
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn wait_until(what: &str, mut done: impl FnMut() -> bool) {
    let end = Instant::now() + CAP;
    while !done() {
        assert!(Instant::now() < end, "{what}");
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn request(folder: &Path, command: &str) -> Run {
    Run {
        argv: vec![command.to_string()],
        cwd: Some(folder.to_path_buf()),
        env: BTreeMap::new(),
    }
}

fn start(
    folder: &Path,
    command: &str,
    drain: Duration,
) -> (UnixStream, UnixStream, JoinHandle<i32>) {
    let request = request(folder, command);
    let (io, theirs) = UnixStream::pair().unwrap();
    let (err, their_err) = UnixStream::pair().unwrap();
    io.set_read_timeout(Some(CAP)).unwrap();
    err.set_read_timeout(Some(CAP)).unwrap();
    let run = std::thread::spawn(move || {
        let secrets = [("K".to_string(), SECRET.to_string())].into();
        let hide = [(SECRET.to_string(), MASK.to_string())].into();
        let streams = Streams {
            io: theirs,
            err: their_err,
        };
        let ending = Ending {
            drain,
            ..Ending::default()
        };
        live::run(&request, &secrets, &hide, &streams, &|| true, &ending)
    });
    (io, err, run)
}

fn all_of(mut from: UnixStream) -> String {
    let mut text = String::new();
    from.read_to_string(&mut text).unwrap();
    text
}

#[test]
fn an_escaped_child_never_shows_the_start_of_a_value() {
    let folder = Folder::new("escaped");
    let (io, err, run) = start(
        &folder.0,
        "/usr/bin/perl -MPOSIX -e 'setsid; $| = 1; print substr($ENV{K}, 0, 8); \
         print STDERR substr($ENV{K}, 0, 8); open F, \">\", \"away\"; print F \"$$\\n\"; close F; sleep 30' & \
         while [ ! -s away ]; do sleep 0.05; done",
        live::DRAIN_LIMIT,
    );
    let (out, err) = (all_of(io), all_of(err));
    let away = libc::pid_t::try_from(folder.number("away")).unwrap();
    unsafe { libc::kill(away, libc::SIGKILL) };
    assert_eq!(run.join().unwrap(), 0);
    assert!(!out.contains(&SECRET[..8]), "{out}");
    assert!(!err.contains(&SECRET[..8]), "{err}");
    assert_eq!((out.as_str(), err.as_str()), (MASK, MASK));
}

#[test]
fn a_slow_reader_gets_everything_the_command_wrote_before_it_ended() {
    const SIZE: usize = 200_000;
    let folder = Folder::new("slow");
    let drain = Duration::from_millis(300);
    let (mut io, err, run) = start(
        &folder.0,
        "head -c 200000 /dev/zero | tr '\\0' x; : > finished",
        drain,
    );
    let mut got = 0;
    let mut buf = [0u8; 1024];
    while !folder.0.join("finished").exists() {
        got += io.read(&mut buf).unwrap();
        std::thread::sleep(Duration::from_millis(1));
    }
    assert!(got < SIZE);
    std::thread::sleep(drain * 4);
    got += all_of(io).len();
    assert_eq!(got, SIZE);
    assert_eq!(all_of(err), "");
    assert_eq!(run.join().unwrap(), 0);
}

#[test]
fn a_running_command_is_listed_until_it_ends() {
    let folder = Folder::new("listed");
    let command = "echo $$ > pid; while [ ! -e go ]; do sleep 0.05; done";
    let (_io, _err, live_run) = start(&folder.0, command, live::DRAIN_LIMIT);
    let live_pid = folder.number("pid");
    assert!(RUNNING.holds(live_pid));
    std::fs::write(folder.0.join("go"), "").unwrap();
    assert_eq!(live_run.join().unwrap(), 0);
    assert!(!RUNNING.holds(live_pid));

    let folder = Folder::new("listed-captured");
    let captured = request(&folder.0, command);
    let plain = std::thread::spawn(move || {
        let none = BTreeMap::new();
        exec::run(&captured, &none, &none, CAP, &|| true)
    });
    let plain_pid = folder.number("pid");
    assert!(RUNNING.holds(plain_pid));
    std::fs::write(folder.0.join("go"), "").unwrap();
    assert_eq!(plain.join().unwrap().exit, 0);
    assert!(!RUNNING.holds(plain_pid));
}

#[test]
fn ending_every_listed_group_ends_the_ones_that_ignore_the_first_signal_too() {
    let folder = Folder::new("ended");
    let groups = Groups::new();
    let spawn = |script: &str| {
        Command::new("/bin/sh")
            .args(["-c", script])
            .current_dir(&folder.0)
            .process_group(0)
            .spawn()
            .unwrap()
    };
    let mut polite = spawn("sleep 30");
    let mut deaf = spawn("trap '' TERM; echo $$ > deaf; sleep 30");
    folder.number("deaf");
    let kept = (groups.keep(polite.id()), groups.keep(deaf.id()));
    let started = Instant::now();
    groups.end_all();
    assert!(started.elapsed() < Duration::from_secs(3));
    for child in [&mut polite, &mut deaf] {
        wait_until("a listed command went on", || {
            child.try_wait().unwrap().is_some()
        });
    }
    let mut late = spawn("sleep 30");
    let held = groups.keep(late.id());
    wait_until("a command listed while closing went on", || {
        late.try_wait().unwrap().is_some()
    });
    drop((kept, held));
    assert!(!groups.holds(late.id()));
}

#[test]
fn only_a_live_run_slows_its_tick() {
    let long_ago = Duration::from_secs(600);
    let quick = exec::tick(Duration::ZERO, false);
    assert_eq!(exec::tick(long_ago, false), quick);
    assert_eq!(exec::tick(Duration::ZERO, true), quick);
    assert!(exec::tick(long_ago, true) > quick);
}
