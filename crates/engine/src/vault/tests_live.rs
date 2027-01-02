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

const HALF: &str = "s3cr3t-Value-Of-";

fn captured(folder: &Path, command: &str) -> exec::Ran {
    let secrets = [("K".to_string(), SECRET.to_string())].into();
    let hide = [(SECRET.to_string(), MASK.to_string())].into();
    exec::run(&request(folder, command), &secrets, &hide, CAP, &|| true)
}

fn ends_in_the_middle_of_a_value(tag: &str, ending: &str) {
    let folder = Folder::new(tag);
    let command = format!("printf {HALF}; printf {HALF} >&2; {ending}");
    let (io, err, run) = start(&folder.0, &command, live::DRAIN_LIMIT);
    let (out, err) = (all_of(io), all_of(err));
    run.join().unwrap();
    let ran = captured(&folder.0, &command);
    let text = |bytes: &[u8]| String::from_utf8_lossy(bytes).into_owned();
    for said in [out, err, text(&ran.stdout), text(&ran.stderr)] {
        assert_eq!(said, MASK, "{ending}");
    }
}

#[test]
fn a_killed_command_never_shows_the_half_of_a_value_it_was_writing() {
    ends_in_the_middle_of_a_value("killed", "kill -KILL $$");
}

#[test]
fn a_command_that_leaves_members_behind_never_shows_the_half_of_a_value() {
    ends_in_the_middle_of_a_value("left", "sleep 30 >/dev/null 2>&1 </dev/null & exit 0");
}

#[test]
fn nothing_ran_to_its_end_once_the_daemon_is_closing() {
    let mut done = Command::new("/usr/bin/true")
        .process_group(0)
        .spawn()
        .unwrap();
    let pid = done.id();
    let status = done.wait().unwrap();
    let groups = Groups::new();
    assert!(exec::ran_to_its_end(status, pid, &groups));
    groups.end_all();
    assert!(!exec::ran_to_its_end(status, pid, &groups));
}

#[test]
fn a_command_that_ran_to_its_end_shows_the_whole_of_its_last_words() {
    let folder = Folder::new("whole");
    let ran = captured(&folder.0, &format!("printf {HALF}"));
    assert_eq!(ran.stdout, HALF.as_bytes());
}

#[test]
fn a_command_that_ended_is_off_the_list_while_its_output_drains() {
    let folder = Folder::new("drains");
    let command = "echo $$ > pid; head -c 200000 /dev/zero; : > finished";
    let (mut io, err, run) = start(&folder.0, command, live::DRAIN_LIMIT);
    let pid = folder.number("pid");
    let mut buf = [0u8; 1024];
    while !folder.0.join("finished").exists() {
        assert!(io.read(&mut buf).unwrap() > 0);
        std::thread::sleep(Duration::from_millis(1));
    }
    wait_until("an ended command stayed listed", || !RUNNING.holds(pid));
    assert!(!run.is_finished());
    all_of(io);
    all_of(err);
    assert_eq!(run.join().unwrap(), 0);
}

#[test]
fn a_group_taken_off_the_list_while_closing_is_not_killed() {
    let folder = Folder::new("taken-off");
    let groups = Groups::new();
    let mut deaf = Command::new("/bin/sh")
        .args(["-c", "trap '' TERM; echo $$ > deaf; sleep 30"])
        .current_dir(&folder.0)
        .process_group(0)
        .spawn()
        .unwrap();
    folder.number("deaf");
    let kept = groups.keep(deaf.id());
    std::thread::scope(|scope| {
        let ending = scope.spawn(|| groups.end_all());
        std::thread::sleep(Duration::from_millis(200));
        drop(kept);
        wait_until("closing never ended", || ending.is_finished());
    });
    std::thread::sleep(Duration::from_millis(100));
    let went_on = deaf.try_wait().unwrap().is_none();
    let group = libc::pid_t::try_from(deaf.id()).unwrap();
    unsafe { libc::kill(-group, libc::SIGKILL) };
    deaf.wait().unwrap();
    assert!(went_on, "a number that isn't listed was killed");
}

#[test]
fn a_captured_run_keeps_its_quick_tick_however_long_it_runs() {
    let folder = Folder::new("quick");
    let looked = std::sync::Mutex::new(Vec::new());
    let started = Instant::now();
    let still = || {
        looked.lock().unwrap().push(started.elapsed());
        true
    };
    let none = BTreeMap::new();
    let ran = exec::run(&request(&folder.0, "sleep 11"), &none, &none, CAP, &still);
    assert_eq!(ran.exit, 0);
    let from = Duration::from_millis(10_200);
    let looks = looked.lock().unwrap();
    let late: Vec<_> = looks.iter().filter(|at| **at >= from).collect();
    let gaps: Vec<_> = late.windows(2).map(|two| *two[1] - *two[0]).collect();
    let calm = exec::tick(Duration::from_secs(600), true);
    let quick = gaps.iter().filter(|gap| **gap < calm).count();
    assert!(quick >= 3, "between the looks: {gaps:?}");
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
