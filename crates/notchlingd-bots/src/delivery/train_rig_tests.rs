use crate::delivery_train::Train;
use notchling_work::delivery::config::{Checks, Config};
use notchling_work::delivery::model::Fetched;
use notchling_work::delivery::model::{MergedPull, Run};
use notchling_work::delivery::shadow::End;
use notchling_work::delivery::source::Source;
use notchling_work::delivery::train::checks::{CheckRun, CheckState};
use notchling_work::delivery::train::host::{
    Branched, Built, Host, HostError, Moved, Reran, RevertPull, RevertPullAsk, GONE,
};
use notchling_work::delivery::train::landed::Look;
use notchling_work::delivery::train::types::{Eject, Flaky, Member, ReadyPull, Standing};
use notchling_work::github::{Error, Repo};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

pub(crate) const NOW: u64 = 1_796_472_000;
pub(crate) const MAIN: &str = "main0";

pub(crate) struct Tmp(PathBuf);

impl Tmp {
    pub(crate) fn new(tag: &str) -> Tmp {
        let dir =
            std::env::temp_dir().join(format!("nl-delivery-train-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("dir");
        Tmp(dir)
    }

    pub(crate) fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for Tmp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

pub(crate) struct FakeSource {
    pub(crate) config: Mutex<Option<String>>,
}

pub(crate) fn config_text(batch: u32) -> String {
    config_text_at(batch, 1)
}

pub(crate) fn config_text_at(batch: u32, phase: u8) -> String {
    let mut config = Config::defaults();
    config.phase = phase;
    config.approvers = vec!["maint".to_string()];
    config.train.batch = batch;
    config.release_feed = Some("https://example.com/appcast.xml".into());
    config.train.max_batch = batch.max(6);
    config.checks = Checks {
        pr: vec!["guard".into()],
        train: vec!["guard".into(), "rust-test".into()],
        extra: BTreeMap::new(),
    };
    serde_json::to_string(&config).expect("config")
}

impl Source for FakeSource {
    fn default_branch(&self, _: &Repo) -> Result<String, Error> {
        Ok("main".into())
    }

    fn config_text(&self, _: &Repo, _: &str) -> Result<Option<String>, Error> {
        Ok(self.config.lock().expect("lock").clone())
    }

    fn merged_pulls(&self, _: &Repo, _: &str, _: u64) -> Result<Fetched<Vec<MergedPull>>, Error> {
        Ok(Fetched {
            value: Vec::new(),
            truncated: false,
        })
    }

    fn runs(&self, _: &Repo, _: u64) -> Result<Fetched<Vec<Run>>, Error> {
        Ok(Fetched {
            value: Vec::new(),
            truncated: false,
        })
    }

    fn issue_created(&self, _: &Repo, _: u64) -> Result<Option<u64>, Error> {
        Ok(None)
    }
}

pub(crate) type Change = Box<dyn FnOnce(&mut Script) + Send>;

#[derive(Default)]
pub(crate) struct Script {
    pub(crate) main: String,
    pub(crate) ready: Vec<ReadyPull>,
    pub(crate) culprits: BTreeSet<u64>,
    pub(crate) conflicts: BTreeSet<u64>,
    pub(crate) flaky: BTreeSet<String>,
    pub(crate) moved_on: Option<String>,
    pub(crate) built: BTreeMap<String, Vec<u64>>,
    pub(crate) attempts: BTreeMap<String, u32>,
    pub(crate) reruns: Vec<String>,
    pub(crate) landed: Vec<(String, String)>,
    pub(crate) ejected: Vec<Eject>,
    pub(crate) quarantined: Vec<Vec<Flaky>>,
    pub(crate) calls: u32,
    pub(crate) fail_rerun: bool,
    pub(crate) nothing_to_rerun: bool,
    pub(crate) vetoed: BTreeSet<u64>,
    pub(crate) mergeless: BTreeSet<u64>,
    pub(crate) rechecks: u32,
    pub(crate) recheck_down: bool,
    pub(crate) before_land: Option<Change>,
    pub(crate) ends: BTreeMap<u64, End>,
    pub(crate) lines: BTreeMap<u64, u64>,
    pub(crate) repro: Option<(String, u64)>,
    pub(crate) persons: Option<std::collections::BTreeSet<u64>>,
    pub(crate) red: BTreeSet<String>,
    pub(crate) red_guard: BTreeSet<String>,
    pub(crate) running: BTreeSet<String>,
    pub(crate) cancelled: BTreeSet<String>,
    pub(crate) silent: BTreeSet<String>,
    pub(crate) rounds: BTreeMap<String, u64>,
    pub(crate) looks: u32,
    pub(crate) refused: BTreeSet<&'static str>,
    pub(crate) down: BTreeSet<&'static str>,
    pub(crate) gone: BTreeSet<&'static str>,
    pub(crate) undos: Vec<(String, String)>,
    pub(crate) branches: Vec<(String, String, String)>,
    pub(crate) revert_conflict: bool,
    pub(crate) revert_paths: Vec<String>,
    pub(crate) revert_pulls: Vec<(u64, String, String)>,
}

type Row = (u64, &'static str, CheckState);

impl Script {
    fn round(&self, sha: &str) -> u64 {
        let landed = self.main == sha || self.landed.iter().any(|(_, to)| to == sha);
        let first = u64::from(landed || !self.built.contains_key(sha));
        self.rounds.get(sha).copied().unwrap_or(first)
    }

    fn test_state(&self, sha: &str, flaked: bool) -> CheckState {
        let members = self.built.get(sha).cloned().unwrap_or_default();
        let broken = members.iter().any(|m| self.culprits.contains(m));
        if self.cancelled.contains(sha) {
            CheckState::Cancelled
        } else if self.running.contains(sha) {
            CheckState::Running
        } else if broken || self.red.contains(sha) || (flaked && self.flaky.contains(sha)) {
            CheckState::Failure
        } else {
            CheckState::Success
        }
    }

    fn rows(&self, sha: &str) -> Vec<Row> {
        let mut rows = Vec::new();
        if self.built.contains_key(sha) {
            rows.push((1, "guard", CheckState::Success));
            rows.push((2, "rust-test", CheckState::Success));
        }
        if self.silent.contains(sha) {
            return rows;
        }
        let guard = match self.red_guard.contains(sha) {
            true => CheckState::Failure,
            false => CheckState::Success,
        };
        for round in 1..=self.round(sha) {
            if round == 1 || guard == CheckState::Failure {
                rows.push((10 * round + 1, "guard", guard));
            }
            rows.push((10 * round + 2, "rust-test", self.test_state(sha, round < 2)));
        }
        rows
    }
}

fn latest(rows: &[Row], mark: u64) -> BTreeMap<&'static str, CheckState> {
    rows.iter()
        .filter(|(id, _, _)| *id > mark)
        .map(|(_, name, state)| (*name, *state))
        .collect()
}

pub(crate) struct FakeHost {
    pub(crate) script: Mutex<Script>,
}

impl FakeHost {
    pub(crate) fn new(ready: Vec<ReadyPull>) -> Arc<FakeHost> {
        Arc::new(FakeHost {
            script: Mutex::new(Script {
                main: MAIN.into(),
                ready,
                ..Script::default()
            }),
        })
    }

    pub(crate) fn with<R>(&self, f: impl FnOnce(&mut Script) -> R) -> R {
        f(&mut self.script.lock().expect("lock"))
    }

    fn up(&self, what: &'static str) -> Result<(), HostError> {
        if self.with(|s| s.down.contains(what)) {
            return Err(HostError::Unavailable("GitHub is rate limiting".into()));
        }
        if self.with(|s| s.gone.contains(what)) {
            return Err(HostError::Unavailable(GONE.into()));
        }
        if self.with(|s| s.refused.contains(what)) {
            return Err(HostError::Refused("The pr switch is off.".into()));
        }
        Ok(())
    }
}

pub(crate) fn pull(number: u64) -> ReadyPull {
    ReadyPull {
        number,
        title: format!("pull {number}"),
        head: format!("h{number}"),
        draft: false,
        approved_at_head: true,
        gate_ok: true,
        checks_green: true,
        base_resolvable: true,
        ready_at: NOW + number,
        priority: false,
        alone: false,
        gate_why: None,
    }
}

impl Host for FakeHost {
    fn on_main(&self, _: &Repo, _: &str, sha: &str) -> Result<bool, HostError> {
        self.up("on_main")?;
        Ok(self.with(|s| s.main == sha || s.landed.iter().any(|(_, to)| to == sha)))
    }

    fn revert_commit(&self, _: &Repo, sha: &str, base: &str) -> Result<String, HostError> {
        self.up("commit")?;
        Ok(self.with(|s| {
            s.undos.push((sha.to_string(), base.to_string()));
            format!("undo-{sha}")
        }))
    }

    fn revert_branch(
        &self,
        _: &Repo,
        name: &str,
        sha: &str,
        start: &str,
        undo: &str,
    ) -> Result<Branched, HostError> {
        self.up("branch")?;
        Ok(self.with(|s| {
            s.branches
                .push((name.to_string(), start.to_string(), undo.to_string()));
            if start == sha {
                Branched::Head(undo.to_string())
            } else if s.revert_conflict {
                Branched::Conflict
            } else {
                Branched::Head(format!("merge-{start}-{undo}"))
            }
        }))
    }

    fn revert_pull(&self, _: &Repo, ask: &RevertPullAsk<'_>) -> Result<RevertPull, HostError> {
        self.up("pull")?;
        Ok(self.with(|s| {
            let found = s
                .revert_pulls
                .iter()
                .find(|(_, name, head)| name == ask.name && head == ask.head)
                .map(|(number, _, _)| *number);
            let number = found.unwrap_or_else(|| {
                let number = 900 + s.revert_pulls.len() as u64;
                s.revert_pulls
                    .push((number, ask.name.to_string(), ask.head.to_string()));
                s.ready.push(ReadyPull {
                    head: ask.head.to_string(),
                    approved_at_head: false,
                    gate_ok: false,
                    ..pull(number)
                });
                number
            });
            RevertPull {
                number,
                paths: s.revert_paths.clone(),
                cut: false,
            }
        }))
    }

    fn main_tip(&self, _: &Repo, _: &str) -> Result<String, HostError> {
        self.up("tip")?;
        Ok(self.with(|s| {
            s.calls += 1;
            s.main.clone()
        }))
    }

    fn ready(&self, _: &Repo, _: &Config) -> Result<Vec<ReadyPull>, HostError> {
        Ok(self.with(|s| {
            s.calls += 1;
            s.ready.clone()
        }))
    }

    fn pull_end(&self, _: &Repo, number: u64) -> Result<End, HostError> {
        self.up("pull_end")?;
        Ok(self.with(|s| s.ends.get(&number).copied().unwrap_or(End::Open)))
    }

    fn check_by_app(&self, _: &Repo, _: &str, name: &str, app: u64) -> Option<bool> {
        self.with(|s| {
            s.repro
                .as_ref()
                .map(|(n, a)| n.as_str() == name && *a == app)
        })
    }

    fn approved_by_person(&self, _: &Repo, _: &Config, member: &Member) -> Option<bool> {
        self.with(|s| s.persons.as_ref().map(|set| set.contains(&member.number)))
    }

    fn changed_lines(&self, _: &Repo, number: u64) -> Option<u64> {
        self.with(|s| s.lines.get(&number).copied())
    }

    fn build(
        &self,
        _: &Repo,
        _: &str,
        n: u64,
        _: &str,
        members: &[Member],
    ) -> Result<Built, HostError> {
        Ok(self.with(|s| {
            s.calls += 1;
            let mut included = Vec::new();
            let mut ejected = Vec::new();
            for m in members {
                if s.conflicts.contains(&m.number) {
                    ejected.push(Eject {
                        number: m.number,
                        head: m.head.clone(),
                        reason: "conflicts".into(),
                    });
                } else {
                    included.push(m.number);
                }
            }
            let sha = format!("cand{n}");
            s.built.insert(sha.clone(), included.clone());
            Built::Done {
                sha,
                included,
                ejected,
            }
        }))
    }

    fn recheck(
        &self,
        _: &Repo,
        _: &Config,
        members: &[Member],
    ) -> Result<Vec<Standing>, HostError> {
        self.with(|s| {
            s.rechecks += 1;
            if s.recheck_down {
                return Err(HostError::Unavailable("gh is down".into()));
            }
            if let Some(change) = s.before_land.take() {
                change(s);
            }
            Ok(members
                .iter()
                .map(|m| {
                    let found = s.ready.iter().find(|p| p.number == m.number);
                    Standing {
                        number: m.number,
                        open: found.is_some(),
                        head: found.map(|p| p.head.clone()).unwrap_or_default(),
                        approved_at_head: found.is_some_and(|p| p.approved_at_head),
                        changes_requested: s.vetoed.contains(&m.number),
                        mergeable: if s.mergeless.contains(&m.number) {
                            Some(false)
                        } else {
                            Some(true)
                        },
                    }
                })
                .collect())
        })
    }

    fn checks(&self, _: &Repo, sha: &str) -> Result<Vec<CheckRun>, HostError> {
        self.up("checks")?;
        Ok(self.with(|s| {
            s.calls += 1;
            let attempt = *s.attempts.entry(sha.to_string()).or_insert(1);
            let test = s.test_state(sha, attempt < 2);
            vec![
                CheckRun {
                    name: "guard".into(),
                    state: CheckState::Success,
                    attempt,
                },
                CheckRun {
                    name: "rust-test".into(),
                    state: test,
                    attempt,
                },
            ]
        }))
    }

    fn rerun(&self, _: &Repo, sha: &str, names: &[String]) -> Result<Reran, HostError> {
        self.up("rerun")?;
        self.with(|s| {
            if s.fail_rerun {
                return Err(HostError::Unavailable("gh is down".into()));
            }
            if s.nothing_to_rerun {
                return Ok(Reran::Nothing(names.to_vec()));
            }
            s.reruns.push(sha.to_string());
            s.attempts.insert(sha.to_string(), 2);
            Ok(Reran::Started)
        })
    }

    fn look(&self, _: &Repo, sha: &str, mark: u64, _: &[String]) -> Result<Look, HostError> {
        self.up("checks")?;
        Ok(self.with(|s| {
            s.looks += 1;
            let rows = s.rows(sha);
            let seen = latest(&rows, mark);
            Look {
                runs: seen
                    .iter()
                    .map(|(name, state)| CheckRun {
                        name: (*name).to_string(),
                        state: *state,
                        attempt: 1,
                    })
                    .collect(),
                again: seen.keys().map(|name| (*name).to_string()).collect(),
                busy: seen.values().any(|state| *state == CheckState::Running),
                last_id: rows
                    .iter()
                    .map(|(id, _, _)| *id)
                    .max()
                    .unwrap_or(0)
                    .max(mark),
                ..Look::default()
            }
        }))
    }

    fn rerun_since(
        &self,
        _: &Repo,
        sha: &str,
        mark: u64,
        names: &[String],
    ) -> Result<Reran, HostError> {
        self.up("rerun")?;
        self.with(|s| {
            if s.fail_rerun {
                return Err(HostError::Unavailable("gh is down".into()));
            }
            let seen = latest(&s.rows(sha), mark);
            if seen.values().any(|state| *state == CheckState::Running) {
                return Err(HostError::Refused(
                    "This workflow is already running".into(),
                ));
            }
            let failing = |name: &&String| {
                matches!(
                    seen.get(name.as_str()),
                    Some(CheckState::Failure | CheckState::Cancelled)
                )
            };
            let idle: Vec<String> = names.iter().filter(|n| !failing(n)).cloned().collect();
            if s.nothing_to_rerun || !idle.is_empty() {
                let all = if idle.is_empty() {
                    names.to_vec()
                } else {
                    idle
                };
                return Ok(Reran::Nothing(all));
            }
            s.reruns.push(sha.to_string());
            let next = s.round(sha) + 1;
            s.rounds.insert(sha.to_string(), next);
            Ok(Reran::Started)
        })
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
        Ok(self.with(|s| {
            s.calls += 1;
            if s.main == tested {
                return Moved::Landed;
            }
            if let Some(other) = s.moved_on.take() {
                s.main = other;
            }
            if s.main != expect {
                return Moved::MainMoved;
            }
            s.main = tested.to_string();
            let done = s.built.get(tested).cloned().unwrap_or_default();
            s.ready.retain(|p| !done.contains(&p.number));
            s.landed.push((expect.to_string(), tested.to_string()));
            Moved::Landed
        }))
    }

    fn eject(&self, _: &Repo, eject: &Eject) -> Result<(), HostError> {
        self.with(|s| {
            s.ready.retain(|p| p.number != eject.number);
            s.ejected.push(eject.clone());
        });
        Ok(())
    }

    fn quarantine(&self, _: &Repo, _: &Config, flaky: &[Flaky], _: u64) -> Result<u64, HostError> {
        self.with(|s| s.quarantined.push(flaky.to_vec()));
        Ok(900)
    }
}

pub(crate) struct Rig {
    pub(crate) host: Arc<FakeHost>,
    pub(crate) source: Arc<FakeSource>,
    pub(crate) tmp: Tmp,
    pub clock: Arc<AtomicU64>,
    pub(crate) train: Arc<Train>,
}

pub(crate) fn rig(tag: &str, ready: Vec<ReadyPull>, batch: u32) -> Rig {
    let host = FakeHost::new(ready);
    let source = Arc::new(FakeSource {
        config: Mutex::new(Some(config_text(batch))),
    });
    let tmp = Tmp::new(tag);
    let clock = Arc::new(AtomicU64::new(NOW));
    let ticking = clock.clone();
    let train = Train::new(
        host.clone(),
        source.clone(),
        tmp.path().to_path_buf(),
        Arc::new(|| vec![("hello-app".to_string(), "octo/hello".to_string())]),
        Arc::new(move || ticking.load(Ordering::SeqCst)),
    );
    Rig {
        host,
        source,
        tmp,
        clock,
        train,
    }
}

pub(crate) fn seed_shadow(rig: &Rig, numbers: &[u64]) {
    for number in numbers {
        let judgement = notchling_work::delivery::shadow::would_merge(
            notchling_work::delivery::tier::Tier::T1,
            false,
            &notchling_work::delivery::evidence::Facts::default(),
        );
        notchling_work::delivery::shadow::observe(
            rig.tmp.path(),
            "octo/hello",
            *number,
            &format!("h{number}"),
            &judgement,
            NOW,
        )
        .expect("record");
    }
}

pub(crate) fn allow_landing(train: &Train, data_dir: &Path) {
    train.merge_switch("octo/hello").set(true);
    notchling_work::delivery::autonomy::set_local(
        data_dir,
        "octo/hello",
        notchling_work::delivery::autonomy::Level::Tiered,
        None,
        "test",
        NOW,
    )
    .expect("level");
}

pub(crate) fn landing_rig(tag: &str, ready: Vec<ReadyPull>, batch: u32) -> Rig {
    let rig = rig(tag, ready, batch);
    allow_landing(&rig.train, rig.tmp.path());
    rig
}

impl Rig {
    pub(crate) fn repo(&self) -> Repo {
        Repo::parse("octo/hello").expect("repo")
    }

    pub(crate) fn tick(&self) -> crate::delivery_train::Report {
        self.train.tick(&self.repo())
    }

    pub(crate) fn settle(&self, most: usize) -> usize {
        for round in 1..=most {
            let report = self.tick();
            assert!(report.error.is_none(), "{report:?}");
            self.clock.fetch_add(60, Ordering::SeqCst);
            if report.position == "idle" && self.host.with(|s| s.ready.is_empty()) {
                return round;
            }
        }
        most
    }

    pub(crate) fn main(&self) -> String {
        self.host.with(|s| s.main.clone())
    }
}
