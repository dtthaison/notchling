use super::*;
use crate::bots_build::{check_manifest, checks_for, main_check, Flavor};
use crate::bots_build_ports::BuildItem;
use crate::bots_build_wire::NoChecks;
use crate::bots_checks::GitBundler;
use notchling_engine::control::plan::PtyScript;
use notchling_engine::control::{Command, LaunchError, LaunchOutput, Launcher, RealLauncher};
use notchling_work::bots::build_state::BuildState;
use notchling_work::checks::bot_box::boxed_in;
use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::io::{BufRead, BufReader};
use std::process::Stdio;
use std::sync::atomic::AtomicU64;
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError};
use std::time::Instant;

const REPO: &str = "NOTCHLING_TRY_REPO";
const COMMIT: &str = "NOTCHLING_TRY_COMMIT";
const DATA: &str = "NOTCHLING_TRY_DATA";
const CHANGED: &str = "NOTCHLING_TRY_CHANGED";
const USUAL_CHANGE: &str =
    "crates/work/src/bots/progress.rs,crates/notchlingd-bots/src/bots/checks_here_short.rs";
const RUST_CHANGE: &str = "const _: () = ();\n\n";
const NAMED: usize = 10;
const WHOLE: Duration = Duration::from_secs(3 * 3_600);
const SETTLE: Duration = Duration::from_secs(10);
const LOOK: Duration = Duration::from_millis(100);
const MEASURE: Duration = Duration::from_secs(30);
const MEASURE_SHARE: u32 = 20;
const GIT_LIMIT: Duration = Duration::from_secs(120);
const LAST_LINES: usize = 40;

type Say = Arc<dyn Fn(String) + Send + Sync>;
type Born = (u64, u64);

fn born(pid: u32) -> Option<(Born, u32)> {
    let mut info: libc::proc_bsdinfo = unsafe { std::mem::zeroed() };
    let size = std::mem::size_of::<libc::proc_bsdinfo>() as libc::c_int;
    let got = unsafe {
        libc::proc_pidinfo(
            pid as libc::c_int,
            libc::PROC_PIDTBSDINFO,
            0,
            (&mut info as *mut libc::proc_bsdinfo).cast(),
            size,
        )
    };
    let start = (info.pbi_start_tvsec, info.pbi_start_tvusec);
    (got == size).then_some((start, info.pbi_ppid))
}

fn children(parent: u32) -> Vec<u32> {
    const OF_ONE_PARENT: u32 = 6;
    let mut pids = vec![0 as libc::c_int; 4_096];
    let size = std::mem::size_of_val(&pids[..]) as libc::c_int;
    let bytes =
        unsafe { libc::proc_listpids(OF_ONE_PARENT, parent, pids.as_mut_ptr().cast(), size) };
    let found = usize::try_from(bytes).unwrap_or(0) / std::mem::size_of::<libc::c_int>();
    pids.truncate(found);
    let real = pids.into_iter().filter(|pid| *pid > 0);
    real.map(|pid| pid as u32).collect()
}

#[derive(Default)]
struct Own(Mutex<BTreeMap<u32, Born>>);

impl Own {
    fn list(&self) -> Vec<u32> {
        let start_of = |pid| born(pid).map(|(start, _)| start);
        let mut seen = self.0.lock().unwrap();
        seen.retain(|pid, start| start_of(*pid) == Some(*start));
        let me = std::process::id();
        let mut queue: Vec<_> = seen.iter().map(|(pid, start)| (*pid, *start)).collect();
        queue.extend(start_of(me).map(|start| (me, start)));
        while let Some((parent, since)) = queue.pop() {
            let kids: Vec<_> = children(parent)
                .into_iter()
                .filter_map(|pid| born(pid).map(|(start, above)| (pid, start, above)))
                .filter(|(_, _, above)| *above == parent)
                .collect();
            if start_of(parent) != Some(since) {
                continue;
            }
            for (pid, start, _) in kids {
                if seen.insert(pid, start) != Some(start) {
                    queue.push((pid, start));
                }
            }
        }
        seen.keys().copied().collect()
    }

    fn pids(self: &Arc<Own>) -> Pids {
        let own = self.clone();
        Pids::of(move || own.list())
    }
}

fn until(most: Duration, mut done: impl FnMut() -> bool) -> bool {
    let end = Instant::now() + most;
    let (_open, never) = channel::<()>();
    loop {
        if done() {
            return true;
        }
        if Instant::now() >= end {
            return false;
        }
        let _ = never.recv_timeout(LOOK);
    }
}

fn size_of(folder: &Path) -> u64 {
    use std::os::unix::fs::MetadataExt;
    let (mut size, mut linked, mut queue) = (0, HashSet::new(), vec![folder.to_path_buf()]);
    while let Some(next) = queue.pop() {
        for path in entries(&next) {
            let Ok(meta) = std::fs::symlink_metadata(&path) else {
                continue;
            };
            if meta.is_dir() {
                queue.push(path);
            } else if meta.nlink() == 1 || linked.insert((meta.dev(), meta.ino())) {
                size += meta.blocks() * 512;
            }
        }
    }
    size
}

fn gb(bytes: u64) -> String {
    format!("{:.1} GB", bytes as f64 / GB as f64)
}

fn row(name: &str, ms: u64, result: impl std::fmt::Debug) -> String {
    let result = format!("{result:?}").to_lowercase();
    format!("{name}: {:.1} s, {result}", ms as f64 / 1_000.0)
}

fn end_of(text: &str) -> Vec<String> {
    let lines: Vec<&str> = text.lines().collect();
    let last = &lines[lines.len().saturating_sub(LAST_LINES)..];
    last.iter().map(|line| format!("    {line}")).collect()
}

struct Part {
    name: String,
    seconds: u64,
    result: CheckResult,
    tests: Option<String>,
    said: String,
}

fn parts_of(log: &str) -> Vec<Part> {
    let steps = log
        .rsplit_once("\nSummary:\n")
        .map_or(log, |(before, _)| before);
    let mut parts: Vec<Part> = Vec::new();
    for line in steps.lines() {
        let words: Vec<&str> = line.split(' ').collect();
        let head = match words[..] {
            [result @ ("PASS" | "FAIL"), name, took] => {
                let seconds = took.strip_suffix('s').and_then(|n| n.parse().ok());
                seconds.map(|seconds| (result, name, seconds))
            }
            _ => None,
        };
        if let Some((result, name, seconds)) = head {
            let passed = result == "PASS";
            parts.push(Part {
                name: name.into(),
                seconds,
                result: if passed {
                    CheckResult::Pass
                } else {
                    CheckResult::Fail
                },
                tests: None,
                said: String::new(),
            });
        } else if let ["PASSED:", count, "tests", "of", name] = words[..] {
            let of = parts.iter_mut().rfind(|part| part.name == name);
            of.into_iter()
                .for_each(|part| part.tests = Some(count.into()));
        } else if let Some(part) = parts.last_mut().filter(|p| p.result != CheckResult::Pass) {
            part.said.push_str(line);
            part.said.push('\n');
        }
    }
    parts
}

fn step_lines(step: &CheckStep, log: &str) -> Vec<String> {
    let mut lines = vec![row(&format!("check/{}", step.name), step.ms, step.result)];
    let facts = [
        ("passed when run again", &step.again),
        ("excused, they fail on the base too", &step.excused),
        ("not on this Mac", &step.missing),
    ];
    for (fact, names) in facts.iter().filter(|(_, names)| !names.is_empty()) {
        let first = names[..names.len().min(NAMED)].join(", ");
        lines.push(format!("  {} {fact}: {first}", names.len()));
    }
    lines.extend(step.part.iter().map(|part| {
        let wide = if part.wide { ", and more could be" } else { "" };
        let crates = part.crates.join(", ");
        format!("  tests of {} crates{wide}: {crates}", part.crates.len())
    }));
    if step.result != CheckResult::Pass {
        lines.extend(end_of(log));
    }
    for part in parts_of(log) {
        let name = format!("check/{}/{}", step.name, part.name);
        lines.push(row(&name, part.seconds * 1_000, part.result));
        let tests = part.tests.iter();
        lines.extend(tests.map(|count| format!("  {count} tests passed")));
        lines.extend(end_of(&part.said));
    }
    lines
}

fn phase_lines(run: &HereRun<'_>, ran: &StepResult) -> Vec<String> {
    let mut lines = vec![row(run.phase.word(), ran.ms, ran.verdict)];
    if ran.verdict != Verdict::Pass {
        lines.extend(end_of(&ran.output));
    }
    let out = run.folder.join("out");
    let result = read_out(&out, RESULT_FILE).filter(|_| run.phase == Phase::Check);
    let checked = result.and_then(|text| serde_json::from_slice::<ResultV1>(&text).ok());
    for step in checked.iter().flat_map(|result| &result.steps) {
        let log = read_out(&out, &step.log).unwrap_or_default();
        lines.extend(step_lines(step, &String::from_utf8_lossy(&log)));
    }
    lines
}

struct Watched {
    inner: Arc<dyn Sandbox>,
    say: Say,
}

impl Sandbox for Watched {
    fn missing(&self) -> Vec<&'static str> {
        self.inner.missing()
    }

    fn run(&self, run: &HereRun<'_>, stop: &dyn Fn() -> bool) -> StepResult {
        let ran = self.inner.run(run, stop);
        phase_lines(run, &ran)
            .into_iter()
            .for_each(|l| (self.say)(l));
        ran
    }

    fn end_left(&self, root: &Path) -> usize {
        self.inner.end_left(root)
    }
}

struct Trial {
    sandbox: Arc<dyn Sandbox>,
    room: Arc<dyn Room>,
    bundler: Arc<dyn Bundler>,
    data: PathBuf,
    home: PathBuf,
    own: Arc<Own>,
    end: Instant,
    settle: Duration,
    left: Box<dyn Fn() -> BTreeSet<u32>>,
    say: Say,
}

struct Disk {
    lowest: AtomicU64,
    largest: AtomicU64,
}

impl Trial {
    fn watched<T>(&self, disk: &Disk, cancel: &CancelToken, work: impl FnOnce() -> T) -> T {
        let (data, own, end) = (&self.data, &self.own, self.end);
        let more =
            |gone: &Receiver<()>, wait| gone.recv_timeout(wait) == Err(RecvTimeoutError::Timeout);
        std::thread::scope(|threads| {
            let (_looking, looked) = channel();
            let (_measuring, measured) = channel();
            threads.spawn(move || loop {
                own.list();
                let free = Statvfs.space(data).map_or(u64::MAX, |space| space.free);
                disk.lowest.fetch_min(free, Ordering::SeqCst);
                if Instant::now() >= end {
                    cancel.cancel();
                }
                if !more(&looked, LOOK) {
                    break;
                }
            });
            threads.spawn(move || loop {
                let began = Instant::now();
                disk.largest.fetch_max(size_of(data), Ordering::SeqCst);
                let rest = (began.elapsed() * MEASURE_SHARE).max(MEASURE);
                if !more(&measured, rest) {
                    break;
                }
            });
            work()
        })
    }

    fn run(&self, request: CheckRequest) -> bool {
        let say = |line: String| (self.say)(line);
        let store = Arc::new(BotStore::in_memory_for_tests());
        let item = WorkItem::new(&request.item.item, "p", "feature", "t", 1);
        store.insert_item(&item).unwrap();
        let here = MacChecks::new(HereParts {
            store,
            outputs: Arc::new(OutputStore::new(&self.data.join("data"))),
            bundler: self.bundler.clone(),
            sandbox: Arc::new(Watched {
                inner: self.sandbox.clone(),
                say: self.say.clone(),
            }),
            room: self.room.clone(),
            root: self.data.join("checks"),
            short: short_root(),
            home: self.home.clone(),
            now: Arc::new(crate::acting_ops::now_ms),
        });
        let missing = here.missing();
        if !missing.is_empty() {
            say(format!("not on this Mac: {}", missing.join(", ")));
        }
        let placed = PlacedChecks::new(Arc::new(NoChecks), here);
        let (disk, cancel) = (
            Disk {
                lowest: AtomicU64::new(u64::MAX),
                largest: AtomicU64::new(0),
            },
            CancelToken::new(),
        );
        let ran = self.watched(&disk, &cancel, || placed.check_until(request, &cancel));
        let passed = match ran {
            _ if cancel.is_cancelled() => {
                say("result: stopped, the time for the whole run was over".into());
                false
            }
            Ok(ChecksResult::Completed { result, .. }) => {
                let bad = |step: &CheckStep| step.result != CheckResult::Pass;
                let passed = !result.steps.is_empty() && !result.steps.iter().any(bad);
                let word = if passed { "passed" } else { "failed" };
                say(format!("result: the check {word}"));
                passed
            }
            Ok(other) => {
                say(format!("result: nothing was checked, {other:?}"));
                false
            }
            Err(failed) => {
                say(format!("result: the check failed, {}", failed.reason));
                false
            }
        };
        let now = size_of(&self.data);
        let largest = disk.largest.load(Ordering::SeqCst).max(now);
        say(format!(
            "data folder: {} at most, {} now",
            gb(largest),
            gb(now)
        ));
        say(format!(
            "lowest free disk: {}",
            gb(disk.lowest.load(Ordering::SeqCst))
        ));
        until(self.settle, || (self.left)().is_empty());
        let left = (self.left)();
        say(format!("programs left over: {} {left:?}", left.len()));
        passed && left.is_empty()
    }
}

struct OwnGit {
    inner: RealLauncher,
    home: PathBuf,
}

impl OwnGit {
    fn new(data: &Path) -> OwnGit {
        let (home, temp) = (data.join("git-home"), data.join("tmp"));
        std::fs::create_dir_all(&home).unwrap();
        std::fs::create_dir_all(&temp).unwrap();
        OwnGit {
            inner: RealLauncher::with_claude(home.join("no-claude")).with_temp_dir(temp),
            home,
        }
    }

    fn said(&self, dir: Option<&Path>, args: &[&str]) -> String {
        let mut argv = vec!["git"];
        argv.extend(dir.iter().flat_map(|dir| ["-C", dir.to_str().unwrap()]));
        argv.extend(args);
        let out = self.run(&Command::new(&argv), GIT_LIMIT).unwrap();
        assert_eq!(out.code, 0, "git {args:?}: {}", out.stderr);
        out.output
    }
}

impl Launcher for OwnGit {
    fn run(&self, command: &Command, timeout: Duration) -> Result<LaunchOutput, LaunchError> {
        let home = self.home.to_str();
        let own = command
            .clone()
            .with_env("HOME", home)
            .with_env("XDG_CONFIG_HOME", home)
            .with_env("GIT_CONFIG_NOSYSTEM", Some("1"))
            .with_env("GIT_AUTHOR_NAME", Some("Tester"))
            .with_env("GIT_AUTHOR_EMAIL", Some("tester@example.com"))
            .with_env("GIT_COMMITTER_NAME", Some("Tester"))
            .with_env("GIT_COMMITTER_EMAIL", Some("tester@example.com"));
        self.inner.run(&own, timeout)
    }

    fn run_pty(&self, _script: &PtyScript) -> Result<bool, LaunchError> {
        Err(LaunchError::Unsupported)
    }
}

struct Change {
    clone: PathBuf,
    base: String,
    head: String,
}

fn change_files(git: &OwnGit, repo: &Path, commit: &str, paths: &str, data: &Path) -> Change {
    let clone = data.join("clone.git");
    let (from, to) = (repo.to_str().unwrap(), clone.to_str().unwrap());
    let quiet = ["clone", "-q", "--bare", "--shared", "--no-tags", "--"];
    git.said(None, &[&quiet[..], &[from, to]].concat());
    let at = |args: &[&str]| git.said(Some(&clone), args).trim_end().to_string();
    let wanted = format!("{commit}^{{commit}}");
    let base = git.said(Some(repo), &["rev-parse", "--verify", &wanted]);
    let base = base.trim_end().to_string();
    at(&["read-tree", &base]);
    for path in paths.split(',') {
        let entry = at(&["ls-tree", &base, "--", path]);
        let found = entry.split_once(" blob ");
        let (mode, _) = found.unwrap_or_else(|| panic!("{path} isn't a file of {commit}"));
        let object = format!("{base}:{path}");
        let text = git.said(Some(&clone), &["cat-file", "blob", &object]);
        let text = if path.ends_with(".rs") {
            format!("{RUST_CHANGE}{text}")
        } else {
            format!("{text}\n")
        };
        let file = data.join("tmp").join("changed");
        std::fs::write(&file, text).unwrap();
        let file = file.to_str().unwrap();
        let blob = at(&["hash-object", "-w", "--no-filters", "--", file]);
        let entry = format!("{mode},{blob},{path}");
        at(&["update-index", "--cacheinfo", &entry]);
    }
    let tree = at(&["write-tree"]);
    let head = at(&["commit-tree", &tree, "-p", &base, "-m", "Try the check"]);
    Change { clone, base, head }
}

fn as_the_builder_asks(change: Change, paths: &str) -> CheckRequest {
    let item = BuildItem {
        organization: PERSONAL_ID.into(),
        project: "p".into(),
        item: "w1".into(),
        run: None,
    };
    let state = BuildState {
        base_sha: Some(change.base),
        head_sha: Some(change.head),
        ..BuildState::default()
    };
    let paths: Vec<String> = paths.split(',').map(str::to_string).collect();
    let kinds = checks_for(main_check(Flavor::Feature), &paths);
    let manifest = check_manifest(&item, &state, 1, kinds, None);
    CheckRequest {
        item,
        repo: "o/r".into(),
        clone: change.clone,
        attempt: 1,
        manifest,
        only: None,
    }
}

fn asked(name: &str) -> String {
    std::env::var(name).unwrap_or_else(|_| panic!("{name} isn't set"))
}

fn own_folder(data: &str, repo: &Path, home: &Path) -> PathBuf {
    let data = std::fs::canonicalize(data).unwrap();
    assert!(data.is_dir() && std::fs::read_dir(&data).unwrap().next().is_none());
    assert!(!data.starts_with(repo) && !home.starts_with(&data));
    data
}

fn real_trial(git: OwnGit, data: PathBuf, home: PathBuf, end: Instant, say: Say) -> Trial {
    let (own, root) = (Arc::new(Own::default()), data.join("checks"));
    let sandbox = MacSandbox::new(home.clone(), data.join("data"), root.clone(), own.pids());
    let started = own.clone();
    Trial {
        sandbox: Arc::new(sandbox),
        room: Arc::new(MacRoom),
        bundler: Arc::new(GitBundler::new(
            Arc::new(git),
            data.join("bots").join("check-bundle-work"),
        )),
        data,
        home,
        own,
        end,
        settle: SETTLE,
        left: Box::new(move || {
            let boxed = boxed_in(&root, &Pids::everyone());
            let boxed = boxed.into_iter().map(|(pid, _)| pid);
            started.list().into_iter().chain(boxed).collect()
        }),
        say,
    }
}

#[test]
#[ignore = "runs a project's whole check in the closed sandbox for up to three hours; by hand, with NOTCHLING_TRY_REPO, NOTCHLING_TRY_COMMIT and NOTCHLING_TRY_DATA"]
fn the_full_check_of_a_real_commit_passes_in_the_closed_sandbox() {
    let end = Instant::now() + WHOLE;
    let home = notchling_platform::paths::home().unwrap();
    let repo = std::fs::canonicalize(asked(REPO)).unwrap();
    let data = own_folder(&asked(DATA), &repo, &home);
    let paths = std::env::var(CHANGED).unwrap_or_else(|_| USUAL_CHANGE.into());
    let git = OwnGit::new(&data);
    tempfile::env::override_temp_dir(&data.join("tmp")).unwrap();
    let change = change_files(&git, &repo, &asked(COMMIT), &paths, &data);
    println!("checks {} on {}", change.head, change.base);
    let say = Arc::new(|line| println!("{line}"));
    let trial = real_trial(git, data, home, end, say);
    assert!(trial.run(as_the_builder_asks(change, &paths)));
}

#[test]
fn a_tiny_project_goes_the_same_way_through_the_real_sandbox() {
    if !sandbox_available() {
        return;
    }
    let r = run_tests::tiny("try-tiny");
    let data = std::fs::canonicalize(temp("try-tiny-data")).unwrap();
    let (git, paths) = (
        OwnGit::new(&data),
        "crates/near/src/lib.rs,crates/tiny/src/lib.rs",
    );
    let change = change_files(&git, &r.repo, &r.base, paths, &data);
    let lines = Arc::new(Mutex::new(Vec::new()));
    let kept = lines.clone();
    let say = Arc::new(move |line| kept.lock().unwrap().push(line));
    let end = Instant::now() + HOUR;
    let mut trial = real_trial(git, data.clone(), r.home.clone(), end, say);
    let (root, pids) = (data.join("checks"), trial.own.pids());
    trial.room = Arc::new(FakeRoom::default());
    trial.left = Box::new(move || {
        let boxed = boxed_in(&root, &pids);
        boxed.into_iter().map(|(pid, _)| pid).collect()
    });
    let passed = trial.run(as_the_builder_asks(change, paths));
    let lines = lines.lock().unwrap();
    assert!(passed, "{lines:#?}");
    let steps = lines.iter().filter(|line| line.ends_with(" s, pass"));
    assert_eq!(steps.count(), 4, "{lines:#?}");
}

const LEAVES: &str =
    "use POSIX; if (!fork) { setsid; $| = 1; print \"$$\\n\"; sysread STDIN, my $b, 1; exit } wait";

#[test]
fn a_program_whose_parent_ended_stays_listed_and_no_program_of_others_ever_is() {
    let own = Own::default();
    let mut parent = std::process::Command::new("perl")
        .args(["-e", LEAVES])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let (open, out) = (parent.stdin.take(), parent.stdout.take().unwrap());
    let mut line = String::new();
    BufReader::new(out).read_line(&mut line).unwrap();
    let kid: u32 = line.trim().parse().unwrap();
    let before = own.list();
    parent.kill().unwrap();
    parent.wait().unwrap();
    let after = own.list();
    let unseen = Own::default().list();
    drop(open);
    let forgotten = until(SETTLE, || !own.list().contains(&kid));
    assert!(before.contains(&kid) && before.contains(&parent.id()));
    assert!(after.contains(&kid) && !after.contains(&parent.id()));
    assert!(!unseen.contains(&kid));
    assert!(forgotten);
    for other in [1, std::process::id(), std::os::unix::process::parent_id()] {
        assert!(!before.contains(&other) && !after.contains(&other));
    }
}

#[test]
fn the_change_is_a_line_in_each_named_file_and_the_checkout_stays_as_it_was() {
    let data = std::fs::canonicalize(temp("try-change")).unwrap();
    let (first, repo) = (data.join("first"), data.join("repo"));
    let git = OwnGit::new(&data);
    std::fs::create_dir_all(first.join("near")).unwrap();
    git.said(Some(&first), &["init", "-q", "-b", "main"]);
    std::fs::write(first.join("near/Cargo.toml"), "[package]\n").unwrap();
    std::fs::write(first.join("Cargo.lock"), "version = 4\n").unwrap();
    std::fs::write(first.join("near/lib.rs"), "use a::b;\n").unwrap();
    git.said(Some(&first), &["add", "-A"]);
    git.said(Some(&first), &["commit", "-q", "-m", "fixture"]);
    let linked = [
        "worktree",
        "add",
        "-q",
        "-b",
        "side",
        repo.to_str().unwrap(),
    ];
    git.said(Some(&first), &linked);
    let state = || git.said(Some(&repo), &["show-ref", "--head"]);
    let before = state();
    let paths = "near/Cargo.toml,near/lib.rs";
    let change = change_files(&git, &repo, "side", paths, &data);
    let at = Some(change.clone.as_path());
    let range = format!("{}..{}", change.base, change.head);
    let stat = git.said(at, &["diff", "--numstat", &range]);
    assert_eq!(stat, "1\t0\tnear/Cargo.toml\n2\t0\tnear/lib.rs\n");
    let text = |path| git.said(at, &["show", &format!("{}:{path}", change.head)]);
    assert_eq!(text("near/Cargo.toml"), "[package]\n\n");
    assert_eq!(text("near/lib.rs"), "const _: () = ();\n\nuse a::b;\n");
    let above = git.said(at, &["rev-parse", &format!("{}^", change.head)]);
    assert_eq!(above.trim(), change.base);
    assert_eq!(state(), before);
    assert_eq!(git.said(Some(&repo), &["status", "--porcelain"]), "");
    let bundler = GitBundler::new(Arc::new(git), data.join("work"));
    let locks = |at: &str| bundler.locks(&change.clone, at).unwrap();
    assert!(locks(&change.head).cargo.is_some());
    assert_eq!(locks(&change.head), locks(&change.base));
    let bundle = data.join("code.bundle");
    let (head, base) = (&change.head, &change.base);
    let made = bundler.bundle(&change.clone, head, base, "job", &bundle);
    assert_eq!(made, Ok(()));
    assert!(bundle.is_file());
}

#[test]
fn the_size_counts_a_linked_file_once_and_follows_no_link() {
    let data = std::fs::canonicalize(temp("try-size")).unwrap();
    let (inside, away) = (data.join("inside"), data.join("away"));
    std::fs::create_dir_all(inside.join("deep")).unwrap();
    std::fs::create_dir_all(&away).unwrap();
    std::fs::write(away.join("large"), vec![1; 3_000_000]).unwrap();
    let file = inside.join("deep").join("file");
    std::fs::write(&file, vec![1; 1_000_000]).unwrap();
    std::fs::hard_link(&file, inside.join("again")).unwrap();
    std::os::unix::fs::symlink(&away, inside.join("link")).unwrap();
    let size = size_of(&inside);
    assert!((1_000_000..1_200_000).contains(&size), "{size}");
}

struct Tried {
    passed: bool,
    lines: Vec<String>,
}

fn tried(tag: &str, sandbox: Arc<dyn Sandbox>, end: Duration, left: &'static [u32]) -> Tried {
    let data = std::fs::canonicalize(temp(tag)).unwrap();
    let lines = Arc::new(Mutex::new(Vec::new()));
    let kept = lines.clone();
    let trial = Trial {
        sandbox,
        room: Arc::new(FakeRoom::default()),
        bundler: Arc::new(FakeBundler),
        home: data.join("home"),
        data,
        own: Arc::new(Own::default()),
        end: Instant::now() + end,
        settle: Duration::ZERO,
        left: Box::new(move || left.iter().copied().collect()),
        say: Arc::new(move |line| kept.lock().unwrap().push(line)),
    };
    let change = Change {
        clone: PathBuf::from("clone"),
        base: "b".repeat(40),
        head: "a".repeat(40),
    };
    let passed = trial.run(as_the_builder_asks(change, USUAL_CHANGE));
    let lines = lines.lock().unwrap().clone();
    Tried { passed, lines }
}

impl Tried {
    fn has(&self, line: &str) -> bool {
        self.lines.iter().any(|l| l == line)
    }
}

fn that_says(result: &'static str, log: String) -> Arc<FakeSandbox> {
    let sandbox = FakeSandbox::default();
    *sandbox.steps.lock().unwrap() = Some(Box::new(move |run, manifest| {
        std::fs::write(run.folder.join("out").join("full.log"), &log).unwrap();
        Some(json!({"job": manifest.job, "sha": manifest.sha, "steps": [
            {"name": "full", "result": result, "ms": 815_500, "log": "full.log",
             "missing": ["cargo-deny"], "part": {"crates": ["work", "bots"], "wide": false}}
        ]}))
    }));
    Arc::new(sandbox)
}

const HOUR: Duration = Duration::from_secs(3_600);

#[test]
fn a_passed_check_names_every_step_with_its_seconds() {
    let log = "PASS cargo-fmt 3s\nPASS rust-test 812s\nPASSED: 5120 tests of rust-test\n\n\
               Summary:\nPASS 3s cargo-fmt\n";
    let r = tried("try-pass", that_says("pass", log.into()), HOUR, &[]);
    assert!(r.passed, "{:?}", r.lines);
    for line in [
        "fetch: 0.0 s, pass",
        "warm: 0.0 s, pass",
        "check: 0.0 s, pass",
        "check/full: 815.5 s, pass",
        "  1 not on this Mac: cargo-deny",
        "  tests of 2 crates: work, bots",
        "check/full/cargo-fmt: 3.0 s, pass",
        "check/full/rust-test: 812.0 s, pass",
        "  5120 tests passed",
        "result: the check passed",
        "programs left over: 0 {}",
    ] {
        assert!(r.has(line), "{line}: {:?}", r.lines);
    }
    let free = r.lines.iter().find_map(|l| {
        let size = l.strip_prefix("lowest free disk: ")?.strip_suffix(" GB")?;
        size.parse::<f64>().ok()
    });
    assert!(free.is_some_and(|gb| gb < 1_000_000.0), "{:?}", r.lines);
}

#[test]
fn a_failed_step_shows_the_last_forty_lines_of_its_own_output() {
    let said: String = (1..=50).map(|n| format!("said {n}\n")).collect();
    let log = format!(
        "PASS cargo-fmt 3s\nFAIL rust-test 812s\n{said}PASS guard-lint 9s\n\nSummary:\nnoise\n"
    );
    let r = tried("try-fail", that_says("fail", log), HOUR, &[]);
    assert!(!r.passed);
    assert!(r.has("check/full/rust-test: 812.0 s, fail"));
    assert!(r.has("check/full/guard-lint: 9.0 s, pass"));
    assert!(r.has("    said 11") && r.has("    said 50"));
    assert!(!r.has("    said 10") && r.has("    noise"), "{:?}", r.lines);
    assert!(r.has("result: the check failed"));

    let r = tried("try-odd", that_says("fail", said), HOUR, &[]);
    assert!(
        r.has("    said 11") && !r.has("    said 10"),
        "{:?}",
        r.lines
    );

    let warm = FakeSandbox::default();
    *warm.said.lock().unwrap() = "no such crate\nbase_unbuilt".into();
    *warm.fails.lock().unwrap() = vec![(Phase::Warm, Verdict::Fail, Some(1))];
    let r = tried("try-warm", Arc::new(warm), HOUR, &[]);
    assert!(r.has("warm: 0.0 s, fail") && r.has("    no such crate"));
}

#[test]
fn a_program_left_over_fails_a_check_that_passed() {
    let r = tried(
        "try-left",
        that_says("pass", String::new()),
        HOUR,
        &[4_000_001],
    );
    assert!(r.has("result: the check passed"));
    assert!(r.has("programs left over: 1 {4000001}"), "{:?}", r.lines);
    assert!(!r.passed);
}

struct Endless;

impl Sandbox for Endless {
    fn missing(&self) -> Vec<&'static str> {
        Vec::new()
    }

    fn end_left(&self, _root: &Path) -> usize {
        0
    }

    fn run(&self, _run: &HereRun<'_>, stop: &dyn Fn() -> bool) -> StepResult {
        let stopped = until(SETTLE, stop);
        StepResult {
            id: BOT_CHECK.into(),
            layer: None,
            verdict: Verdict::Timeout,
            exit: None,
            ms: 1,
            output: format!("stopped: {stopped}"),
            output_cut: false,
        }
    }
}

#[test]
fn the_run_ends_when_its_whole_time_is_over() {
    let r = tried("try-late", Arc::new(Endless), LOOK * 3, &[]);
    assert!(!r.has("    stopped: false"), "{:?}", r.lines);
    assert!(r.has("result: stopped, the time for the whole run was over"));
    assert!(!r.passed);
}
