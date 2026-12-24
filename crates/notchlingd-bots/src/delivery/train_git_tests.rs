use crate::delivery_train::rig_tests::{allow_landing, config_text, FakeSource, Tmp, NOW};
use crate::delivery_train::{Report, Train};
use notchling_work::delivery::config::Config;
use notchling_work::delivery::train::checks::{CheckRun, CheckState};
use notchling_work::delivery::train::host::{Built, Host, HostError, Moved, Reran};
use notchling_work::delivery::train::landed::Look;
use notchling_work::delivery::train::types::{Eject, Flaky, Member, ReadyPull, Standing};
use notchling_work::github::Repo;
use std::collections::{BTreeMap, BTreeSet};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const GIT_DEADLINE: Duration = Duration::from_secs(30);
const FIXED_DATE: &str = "2026-12-06T12:00:00+00:00";
const OUTER: [&str; 8] = [
    "GIT_DIR",
    "GIT_WORK_TREE",
    "GIT_INDEX_FILE",
    "GIT_OBJECT_DIRECTORY",
    "GIT_ALTERNATE_OBJECT_DIRECTORIES",
    "GIT_QUARANTINE_PATH",
    "GIT_CONFIG_PARAMETERS",
    "GIT_CONFIG_COUNT",
];

fn git(dir: &Path, args: &[&str]) -> (bool, String) {
    let mut command = Command::new("git");
    command
        .args(args)
        .current_dir(dir)
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GIT_AUTHOR_NAME", "Test")
        .env("GIT_AUTHOR_EMAIL", "test@example.invalid")
        .env("GIT_COMMITTER_NAME", "Test")
        .env("GIT_COMMITTER_EMAIL", "test@example.invalid")
        .env("GIT_AUTHOR_DATE", FIXED_DATE)
        .env("GIT_COMMITTER_DATE", FIXED_DATE)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    for name in OUTER {
        command.env_remove(name);
    }
    let mut child = command.spawn().expect("git starts");
    let mut out = child.stdout.take().expect("stdout");
    let mut err = child.stderr.take().expect("stderr");
    let stdout = std::thread::spawn(move || {
        let mut text = String::new();
        let _ = out.read_to_string(&mut text);
        text
    });
    let stderr = std::thread::spawn(move || {
        let mut text = String::new();
        let _ = err.read_to_string(&mut text);
        text
    });
    let start = Instant::now();
    let status = loop {
        if let Some(status) = child.try_wait().expect("git state") {
            break status;
        }
        if start.elapsed() > GIT_DEADLINE {
            let _ = child.kill();
            let _ = child.wait();
            let text = stderr.join().unwrap_or_default();
            panic!("git {args:?} did not finish in {GIT_DEADLINE:?}: {text}");
        }
        std::thread::sleep(Duration::from_millis(5));
    };
    let _ = stderr.join();
    (
        status.success(),
        stdout.join().unwrap_or_default().trim().to_string(),
    )
}

fn must(dir: &Path, args: &[&str]) -> String {
    let (ok, text) = git(dir, args);
    assert!(ok, "git {args:?} failed");
    text
}

#[derive(Default)]
struct Seen {
    pulls: BTreeMap<u64, String>,
    ejected: Vec<Eject>,
    attempts: BTreeMap<String, u32>,
    reruns: Vec<String>,
    quarantined: usize,
    landed: Vec<(String, String)>,
    green: BTreeSet<String>,
}

struct GitHost {
    dir: PathBuf,
    seen: Mutex<Seen>,
}

impl GitHost {
    fn with<R>(&self, f: impl FnOnce(&mut Seen) -> R) -> R {
        f(&mut self.seen.lock().expect("lock"))
    }

    fn tree_has(&self, sha: &str, name: &str) -> bool {
        must(&self.dir, &["ls-tree", "-r", "--name-only", sha])
            .lines()
            .any(|line| line == name)
    }
}

impl Host for GitHost {
    fn main_tip(&self, _: &Repo, _: &str) -> Result<String, HostError> {
        Ok(must(&self.dir, &["rev-parse", "refs/heads/main"]))
    }

    fn on_main(&self, _: &Repo, branch: &str, sha: &str) -> Result<bool, HostError> {
        Ok(git(&self.dir, &["merge-base", "--is-ancestor", sha, branch]).0)
    }

    fn ready(&self, _: &Repo, _: &Config) -> Result<Vec<ReadyPull>, HostError> {
        let pulls = self.with(|s| s.pulls.clone());
        Ok(pulls
            .into_iter()
            .filter(|(_, head)| !git(&self.dir, &["merge-base", "--is-ancestor", head, "main"]).0)
            .map(|(number, head)| ReadyPull {
                number,
                title: format!("pull {number}"),
                head,
                draft: false,
                approved_at_head: true,
                gate_ok: true,
                gate_why: None,
                checks_green: true,
                base_resolvable: true,
                ready_at: NOW + number,
                priority: false,
                alone: false,
            })
            .collect())
    }

    fn recheck(
        &self,
        _: &Repo,
        _: &Config,
        members: &[Member],
    ) -> Result<Vec<Standing>, HostError> {
        let pulls = self.with(|s| s.pulls.clone());
        Ok(members
            .iter()
            .map(|m| Standing {
                number: m.number,
                open: pulls.contains_key(&m.number),
                head: pulls.get(&m.number).cloned().unwrap_or_default(),
                approved_at_head: true,
                changes_requested: false,
                mergeable: Some(true),
            })
            .collect())
    }

    fn build(
        &self,
        _: &Repo,
        _: &str,
        n: u64,
        base: &str,
        members: &[Member],
    ) -> Result<Built, HostError> {
        let mut tip = base.to_string();
        let mut included = Vec::new();
        let mut ejected = Vec::new();
        for member in members {
            let (clean, out) = git(
                &self.dir,
                &["merge-tree", "--write-tree", &tip, &member.head],
            );
            if !clean {
                ejected.push(Eject {
                    number: member.number,
                    head: member.head.clone(),
                    reason: "conflicts".into(),
                });
                continue;
            }
            let tree = out.lines().next().unwrap_or_default().to_string();
            let message = format!("Merge #{} (train {n})", member.number);
            tip = must(
                &self.dir,
                &[
                    "commit-tree",
                    &tree,
                    "-p",
                    &tip,
                    "-p",
                    &member.head,
                    "-m",
                    &message,
                ],
            );
            included.push(member.number);
        }
        must(
            &self.dir,
            &["update-ref", &format!("refs/heads/train/main/{n}"), &tip],
        );
        Ok(Built::Done {
            sha: tip,
            included,
            ejected,
        })
    }

    fn checks(&self, _: &Repo, sha: &str) -> Result<Vec<CheckRun>, HostError> {
        let attempt = self.with(|s| *s.attempts.entry(sha.to_string()).or_insert(1));
        let broken = self.tree_has(sha, "BROKEN");
        let flaky = self.tree_has(sha, "FLAKY") && attempt < 2;
        let state = if broken || flaky {
            CheckState::Failure
        } else {
            CheckState::Success
        };
        if state == CheckState::Success {
            self.with(|s| s.green.insert(sha.to_string()));
        }
        Ok(["guard", "rust-test"]
            .iter()
            .map(|name| CheckRun {
                name: (*name).into(),
                state: if *name == "rust-test" {
                    state
                } else {
                    CheckState::Success
                },
                attempt,
            })
            .collect())
    }

    fn rerun(&self, _: &Repo, sha: &str, _: &[String]) -> Result<Reran, HostError> {
        self.with(|s| {
            s.reruns.push(sha.to_string());
            s.attempts.insert(sha.to_string(), 2);
        });
        Ok(Reran::Started)
    }

    fn look(&self, _: &Repo, _: &str, _: u64, _: &[String]) -> Result<Look, HostError> {
        Err(HostError::NotSetUp("nothing watches main here".into()))
    }

    fn rerun_since(&self, _: &Repo, _: &str, _: u64, _: &[String]) -> Result<Reran, HostError> {
        Err(HostError::NotSetUp("nothing watches main here".into()))
    }

    fn diagnose(&self, _: &Repo, _: &str, _: &[String]) -> Result<Vec<Flaky>, HostError> {
        Ok(vec![Flaky {
            test: "mod::flaky_one".into(),
            check: "rust-test".into(),
            os: None,
            evidence: vec![
                "https://github.com/octo/hello/actions/runs/1/attempts/1".into(),
                "https://github.com/octo/hello/actions/runs/1/attempts/2".into(),
            ],
        }])
    }

    fn fast_forward(
        &self,
        _: &Repo,
        _: &str,
        expect: &str,
        tested: &str,
    ) -> Result<Moved, HostError> {
        let now = must(&self.dir, &["rev-parse", "refs/heads/main"]);
        if now == tested {
            return Ok(Moved::Landed);
        }
        if now != expect {
            return Ok(Moved::MainMoved);
        }
        if !git(&self.dir, &["merge-base", "--is-ancestor", expect, tested]).0 {
            return Err(HostError::Refused("not a fast-forward".into()));
        }
        let (ok, _) = git(
            &self.dir,
            &["update-ref", "refs/heads/main", tested, expect],
        );
        if !ok {
            return Ok(Moved::MainMoved);
        }
        self.with(|s| s.landed.push((expect.to_string(), tested.to_string())));
        Ok(Moved::Landed)
    }

    fn eject(&self, _: &Repo, eject: &Eject) -> Result<(), HostError> {
        self.with(|s| {
            s.pulls.remove(&eject.number);
            s.ejected.push(eject.clone());
        });
        Ok(())
    }

    fn quarantine(&self, _: &Repo, _: &Config, _: &[Flaky], _: u64) -> Result<u64, HostError> {
        self.with(|s| s.quarantined += 1);
        Ok(900)
    }
}

struct Pull {
    number: u64,
    files: Vec<(&'static str, &'static str)>,
}

struct Lab {
    host: Arc<GitHost>,
    train: Arc<Train>,
    clock: Arc<AtomicU64>,
    start: String,
    _tmp: Tmp,
}

fn lab(tag: &str, batch: u32, pulls: Vec<Pull>) -> Lab {
    let tmp = Tmp::new(tag);
    let dir = tmp.path().join("repo");
    std::fs::create_dir_all(&dir).expect("repo dir");
    must(&dir, &["init", "-q", "-b", "main", "--template="]);
    std::fs::write(dir.join("base.txt"), "base\n").expect("base");
    must(&dir, &["add", "."]);
    must(&dir, &["commit", "-q", "-m", "base"]);
    let start = must(&dir, &["rev-parse", "main"]);
    let mut heads = BTreeMap::new();
    for pull in pulls {
        let branch = format!("pr{}", pull.number);
        must(&dir, &["checkout", "-q", "-b", &branch, &start]);
        for (name, text) in &pull.files {
            std::fs::write(dir.join(name), text).expect("file");
        }
        must(&dir, &["add", "."]);
        must(
            &dir,
            &["commit", "-q", "-m", &format!("pull {}", pull.number)],
        );
        heads.insert(pull.number, must(&dir, &["rev-parse", "HEAD"]));
    }
    must(&dir, &["checkout", "-q", "--detach", &start]);
    let host = Arc::new(GitHost {
        dir,
        seen: Mutex::new(Seen {
            pulls: heads,
            ..Seen::default()
        }),
    });
    let source = Arc::new(FakeSource {
        config: Mutex::new(Some(config_text(batch))),
    });
    let clock = Arc::new(AtomicU64::new(NOW));
    let ticking = clock.clone();
    let train = Train::new(
        host.clone(),
        source,
        tmp.path().join("data"),
        Arc::new(|| vec![("hello-app".to_string(), "octo/hello".to_string())]),
        Arc::new(move || ticking.load(Ordering::SeqCst)),
    );
    allow_landing(&train, &tmp.path().join("data"));
    Lab {
        host,
        train,
        clock,
        start,
        _tmp: tmp,
    }
}

impl Lab {
    fn tick(&self) -> Report {
        let report = self.train.tick(&Repo::parse("octo/hello").expect("repo"));
        assert!(report.error.is_none(), "{report:?}");
        self.clock.fetch_add(60, Ordering::SeqCst);
        report
    }

    fn settle(&self) {
        for _ in 0..40 {
            let report = self.tick();
            let waiting = self
                .host
                .ready(
                    &Repo::parse("octo/hello").expect("repo"),
                    &Config::defaults(),
                )
                .map(|list| list.len())
                .unwrap_or(0);
            if report.position == "idle" && waiting == 0 {
                return;
            }
        }
        panic!("the train did not settle");
    }

    fn main(&self) -> String {
        must(&self.host.dir, &["rev-parse", "refs/heads/main"])
    }

    fn has(&self, name: &str) -> bool {
        self.host.tree_has("main", name)
    }

    fn merges(&self) -> usize {
        must(
            &self.host.dir,
            &["rev-list", "--first-parent", "--merges", "--count", "main"],
        )
        .parse()
        .expect("count")
    }

    fn only_fast_forwards(&self) {
        let landed = self.host.with(|s| s.landed.clone());
        let green = self.host.with(|s| s.green.clone());
        let tested: Vec<String> = must(
            &self.host.dir,
            &[
                "for-each-ref",
                "--format=%(objectname)",
                "refs/heads/train/main",
            ],
        )
        .lines()
        .map(str::to_string)
        .collect();
        let mut at = self.start.clone();
        for (old, new) in &landed {
            assert_eq!(*old, at);
            assert!(git(&self.host.dir, &["merge-base", "--is-ancestor", old, new]).0);
            assert!(green.contains(new), "{new} landed without a green run");
            assert!(tested.contains(new), "{new} is not a train candidate");
            at = new.clone();
        }
        assert_eq!(at, self.main());
    }
}

fn plain(number: u64, name: &'static str) -> Pull {
    Pull {
        number,
        files: vec![(name, "x\n")],
    }
}

#[test]
fn a_clean_batch_lands_as_the_exact_tested_commit() {
    let lab = lab(
        "git-clean",
        3,
        vec![plain(1, "a.txt"), plain(2, "b.txt"), plain(3, "c.txt")],
    );
    lab.tick();
    assert_eq!(lab.main(), lab.start);
    lab.settle();
    let candidate = must(&lab.host.dir, &["rev-parse", "refs/heads/train/main/1"]);
    assert_eq!(lab.main(), candidate);
    assert_eq!(lab.merges(), 3);
    assert_eq!(lab.host.with(|s| s.landed.len()), 1);
    for name in ["a.txt", "b.txt", "c.txt"] {
        assert!(lab.has(name));
    }
    for head in lab
        .host
        .with(|s| s.pulls.values().cloned().collect::<Vec<_>>())
    {
        assert!(
            git(
                &lab.host.dir,
                &["merge-base", "--is-ancestor", &head, "main"]
            )
            .0
        );
    }
    lab.only_fast_forwards();
}

#[test]
fn a_breaking_pull_never_reaches_main_and_the_others_do() {
    let lab = lab(
        "git-bisect",
        4,
        vec![
            plain(1, "a.txt"),
            plain(2, "b.txt"),
            Pull {
                number: 3,
                files: vec![("c.txt", "x\n"), ("BROKEN", "x\n")],
            },
            plain(4, "d.txt"),
        ],
    );
    lab.settle();
    let ejected = lab.host.with(|s| s.ejected.clone());
    assert_eq!(ejected.len(), 1);
    assert_eq!(ejected[0].number, 3);
    for name in ["a.txt", "b.txt", "d.txt"] {
        assert!(lab.has(name), "{name}");
    }
    assert!(!lab.has("c.txt"));
    assert!(!lab.has("BROKEN"));
    assert!(must(
        &lab.host.dir,
        &["log", "--format=%H", "main", "--", "BROKEN"]
    )
    .is_empty());
    lab.only_fast_forwards();
}

#[test]
fn a_flaky_candidate_is_rerun_once_never_lands_and_goes_to_quarantine() {
    let lab = lab(
        "git-flaky",
        2,
        vec![
            Pull {
                number: 1,
                files: vec![("a.txt", "x\n"), ("FLAKY", "x\n")],
            },
            plain(2, "b.txt"),
        ],
    );
    for _ in 0..8 {
        lab.tick();
        assert_eq!(lab.main(), lab.start);
    }
    let reruns = lab.host.with(|s| s.reruns.clone());
    assert!(!reruns.is_empty());
    let mut once = reruns.clone();
    once.sort();
    once.dedup();
    assert_eq!(once.len(), reruns.len());
    assert!(lab.host.with(|s| s.quarantined) >= 1);
    assert!(lab.host.with(|s| s.landed.is_empty()));
}

#[test]
fn a_pull_that_conflicts_with_one_ahead_of_it_is_sent_back() {
    let lab = lab(
        "git-conflict",
        3,
        vec![
            Pull {
                number: 1,
                files: vec![("base.txt", "one\n")],
            },
            Pull {
                number: 2,
                files: vec![("base.txt", "two\n")],
            },
            plain(3, "c.txt"),
        ],
    );
    lab.settle();
    let ejected = lab.host.with(|s| s.ejected.clone());
    assert_eq!(ejected.len(), 1);
    assert_eq!(ejected[0].number, 2);
    assert!(lab.has("c.txt"));
    assert_eq!(
        must(&lab.host.dir, &["show", "main:base.txt"]),
        "one".to_string()
    );
    lab.only_fast_forwards();
}

#[test]
fn a_main_that_moved_during_the_run_is_never_overwritten() {
    let lab = lab("git-moved", 2, vec![plain(1, "a.txt"), plain(2, "b.txt")]);
    lab.tick();
    let dir = &lab.host.dir;
    let tree = must(dir, &["rev-parse", &format!("{}^{{tree}}", lab.start)]);
    let outside = must(
        dir,
        &["commit-tree", &tree, "-p", &lab.start, "-m", "outside"],
    );
    must(
        dir,
        &["update-ref", "refs/heads/main", &outside, &lab.start],
    );
    lab.tick();
    lab.tick();
    assert_eq!(lab.main(), outside);
    assert!(lab.host.with(|s| s.landed.is_empty()));
    assert!(lab.host.with(|s| s.ejected.is_empty()));
    lab.settle();
    let landed = lab.host.with(|s| s.landed.clone());
    assert_eq!(landed.len(), 1);
    assert_eq!(landed[0].0, outside);
    assert!(git(dir, &["merge-base", "--is-ancestor", &outside, "main"]).0);
    assert!(lab.has("a.txt") && lab.has("b.txt"));
}

#[test]
fn a_commit_that_does_not_descend_from_main_is_refused() {
    let lab = lab("git-refused", 1, vec![plain(1, "a.txt")]);
    let dir = &lab.host.dir;
    let head = lab.host.with(|s| s.pulls[&1].clone());
    let tree = must(dir, &["rev-parse", &format!("{}^{{tree}}", lab.start)]);
    let outside = must(
        dir,
        &["commit-tree", &tree, "-p", &lab.start, "-m", "outside"],
    );
    must(
        dir,
        &["update-ref", "refs/heads/main", &outside, &lab.start],
    );
    let repo = Repo::parse("octo/hello").expect("repo");
    let answer = lab.host.fast_forward(&repo, "main", &outside, &head);
    assert_eq!(answer, Err(HostError::Refused("not a fast-forward".into())));
    assert_eq!(lab.main(), outside);
    let behind = lab.host.fast_forward(&repo, "main", &lab.start, &head);
    assert_eq!(behind, Ok(Moved::MainMoved));
    assert_eq!(lab.main(), outside);
}
