use super::*;
use crate::bots_build::{BuildParts, BuildTiming};
use crate::bots_build::{BuildPicks, PROOF_KIND};
use crate::bots_build_ci::{Ci, CiRead};
use crate::bots_build_fakes::BuildFakes;
use crate::bots_build_gates::{DiffStat, FakeDiffs};
use crate::bots_build_gates::{Gate0, Preflights};
use crate::bots_build_notices::NoBuildNotices;
use crate::bots_build_ports::*;
use crate::bots_ops::tests::{rig, Rig};
use crate::bots_ports::FakeClock;
use crate::bots_publish::{Keys, RealPublish};
use crate::bots_replay_host::FileHost;
use crate::cited::Cited;
use crate::consent_testkit::{agent_caller, app_caller};
use crate::switches::SwitchFlag;
use notchling_work::bots::proof::{CommitRole, FindingCounts, ProofCommit, Repro, ReviewVerdict};
use notchling_work::bots::publish::Failure;
use notchling_work::bots::replay::Gate;
use notchling_work::bots::review_state::ProjectRepo;
use notchling_work::github::write::{AppClient, WriteTransport};
use notchling_work::github::write_fake::{FakeWrite, FAKE_JWT};
use std::sync::Mutex;
use std::time::Duration;
use zeroize::Zeroizing;

const SPEC: &str = r#"{"goal":"Fix it","kind":"bug","where":["crates/engine/"],"adds":["changes/7.md"],"size":"S","protected":[]}"#;

fn case(issue: u64, kind: &str) -> Value {
    json!({
        "issue": issue, "title": format!("Fix {issue}"), "kind": kind,
        "base": "abcdef1234", "fix": "1234567abc", "fixFiles": 2, "fixLines": 30,
        "spec": serde_json::from_str::<Value>(SPEC).unwrap()
    })
}

fn set_text(cases: Vec<Value>) -> String {
    json!({"set": "notchling", "project": "p", "repo": "o/r", "cases": cases}).to_string()
}

fn pick(model: &str) -> ModelPick {
    ModelPick {
        tool: "agy".into(),
        model: model.into(),
        effort: "high".into(),
    }
}

struct Host {
    text: Mutex<Option<String>>,
    fakes: Arc<BuildFakes>,
    diffs: Arc<FakeDiffs>,
    ready: Mutex<bool>,
    write: Mutex<Option<Arc<dyn Write>>>,
    limit: Duration,
    dir: PathBuf,
}

impl Host {
    fn new(dir: &std::path::Path, text: Option<String>) -> Arc<Host> {
        let diffs = FakeDiffs::new();
        diffs.set(Ok(DiffStat {
            paths: vec!["crates/engine/src/a.rs".into(), "changes/7.md".into()],
            added: vec!["changes/7.md".into()],
            files: 2,
            lines: 30,
            protected: vec![],
            diff: "diff".into(),
        }));
        Arc::new(Host {
            text: Mutex::new(text),
            fakes: Arc::new(BuildFakes::default()),
            diffs,
            ready: Mutex::new(true),
            write: Mutex::new(None),
            limit: Duration::from_secs(30),
            dir: dir.to_path_buf(),
        })
    }

    fn good_case(&self) {
        let f = &self.fakes;
        f.write.enqueue(Ok(WriteResult {
            worktree: self.dir.join("wt"),
            head: "h1".into(),
            commits: vec![
                ProofCommit {
                    sha: "h1-t".into(),
                    role: CommitRole::Test,
                },
                ProofCommit {
                    sha: "h1-f".into(),
                    role: CommitRole::Fix,
                },
            ],
            test: Some(CheckTest {
                kind: TestKind::Cargo,
                package: "notchling-engine".into(),
                filter: "count".into(),
            }),
            summary: None,
        }));
        f.budget.enqueue(Ok(BudgetResult {
            five_hour_share: 0.1,
            week_share: 0.2,
            bot_week_share: 0.05,
            resets_at: None,
        }));
        let step = |name: &str, result| CheckStep {
            name: name.into(),
            result,
            ms: 1,
            log: String::new(),
            again: Vec::new(),
            excused: Vec::new(),
            missing: Vec::new(),
            part: None,
        };
        f.checks.enqueue(Ok(ChecksResult::Completed {
            node: "m1".into(),
            result: ResultV1 {
                job: "j".into(),
                sha: "h1".into(),
                steps: vec![
                    step("repro_main", CheckResult::Fail),
                    step("repro_branch", CheckResult::Pass),
                ],
                repro: Some(Repro {
                    main: CheckResult::Fail,
                    branch: CheckResult::Pass,
                }),
            },
            outputs: vec![],
        }));
        f.checks.enqueue(Ok(ChecksResult::Completed {
            node: "m1".into(),
            result: ResultV1 {
                job: "j".into(),
                sha: "h1".into(),
                steps: vec![
                    step("fmt", CheckResult::Pass),
                    step("clippy", CheckResult::Pass),
                ],
                repro: None,
            },
            outputs: vec![],
        }));
        f.review.enqueue(Ok(StepReviewResult {
            pick: pick("gpt"),
            verdict: ReviewVerdict::Merge,
            findings: FindingCounts { must: 0, should: 0 },
            output: None,
            notes: Vec::new(),
        }));
    }
}

impl ReplayHost for Host {
    fn set_text(&self, name: &str) -> Option<String> {
        (name == "notchling")
            .then(|| self.text.lock().unwrap().clone())
            .flatten()
    }

    fn ports(&self, _project: &str) -> Result<ReplayPorts, NoPorts> {
        if !*self.ready.lock().unwrap() {
            return Err(NoPorts::Builder);
        }
        let write: Arc<dyn Write> = self
            .write
            .lock()
            .unwrap()
            .clone()
            .unwrap_or_else(|| self.fakes.clone());
        Ok(ReplayPorts {
            write,
            checks: self.fakes.clone(),
            review: self.fakes.clone(),
            budget: self.fakes.clone(),
            diffs: self.diffs.clone(),
            picks: BuildPicks {
                writer: pick("carbon"),
                step_up: pick("fable"),
            },
            clones: self.dir.join("clones"),
            root: self.dir.clone(),
            case_limit: self.limit,
            bind: None,
            trees: None,
        })
    }
}

pub(crate) struct Setup {
    pub(crate) r: Rig,
    host: Arc<Host>,
    pub(crate) replay: Arc<BotsReplay>,
    dir: PathBuf,
}

impl Drop for Setup {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn inline() -> Spawn {
    Arc::new(|job| job())
}

fn setup(tag: &str, cases: Vec<Value>, spawn: Spawn) -> Setup {
    let r = rig(tag, true);
    r.app(
        ops::BOTS_INSTALL,
        json!({"template": "maintainer", "project": "p", "only": ["builder"]}),
    )
    .unwrap();
    let dir = std::env::temp_dir().join(format!("nl-replay-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let host = Host::new(&dir, Some(set_text(cases)));
    let replay = BotsReplay::new(
        r.ops.clone(),
        host.clone(),
        &dir,
        spawn,
        FakeClock::at(1_000_000),
    );
    Setup {
        r,
        host,
        replay,
        dir,
    }
}

pub(crate) fn one_case(tag: &str) -> Setup {
    let s = setup(tag, vec![case(1, "bug")], inline());
    s.host.good_case();
    s
}

impl Setup {
    fn app(&self, op: &str, args: Value) -> Result<Value, ApiError> {
        self.replay.call(&app_caller(), op, &args)
    }

    fn agent(&self, op: &str, args: Value) -> Result<Value, ApiError> {
        self.replay.call(&agent_caller(), op, &args)
    }
}

fn reason(e: ApiError) -> String {
    e.data.unwrap()["reason"].as_str().unwrap().to_string()
}

#[test]
fn a_replay_runs_each_case_with_the_publisher_faked_and_the_write_transport_untouched() {
    let s = setup("run", vec![case(1, "bug"), case(2, "bug")], inline());
    s.host.good_case();
    s.host.good_case();
    let started = s
        .app(ops::BOTS_REPLAY, json!({"set": "notchling"}))
        .unwrap();
    assert_eq!(started["state"], "running");
    assert_eq!(started["total"], 2);
    let id = started["id"].as_str().unwrap().to_string();
    let done = s.app(ops::BOTS_REPLAYS, json!({"id": id})).unwrap();
    assert_eq!(done["state"], "done");
    assert_eq!(done["done"], 2);
    assert_eq!(done["passed"], 2);
    assert_eq!(done["transportCalls"], 0);
    let cases = done["cases"].as_array().unwrap();
    assert_eq!(cases.len(), 2);
    for c in cases {
        assert_eq!(c["outcome"], "pass");
        assert_eq!(c["passed"], true);
        assert_eq!(c["verdict"], "merge");
        assert_eq!(c["size"], "S");
        assert_eq!(c["files"], 2);
        assert_eq!(c["lines"], 30);
        assert_eq!(c["fixLines"], 30);
        for g in ["g2", "g3", "g4", "g5", "g6"] {
            assert_eq!(c["gates"][g], json!(Gate::Pass), "{g}");
        }
        assert_eq!(
            c["blocked"],
            json!([
                "push",
                "draft_pr",
                "ready",
                "label:notchling:ready",
                "comment"
            ])
        );
    }
    assert!(s.host.fakes.publish.calls().is_empty());
    let writes = s.host.fakes.write.calls();
    assert_eq!(writes.len(), 2);
    assert!(writes.iter().all(|w| w.base == "abcdef1234"));
    assert!(!s.dir.join("bots/replays/work").join(&id).exists());
    let listed = s.app(ops::BOTS_REPLAYS, json!({})).unwrap();
    assert_eq!(listed["replays"].as_array().unwrap().len(), 1);
    assert_eq!(listed["replays"][0]["passed"], 2);
    assert!(listed["replays"][0].get("cases").is_none());
    assert_eq!(PROOF_KIND, "proof");
}

#[test]
fn a_case_that_cannot_be_written_fails_and_items_pick_one_case() {
    let s = setup("fail", vec![case(1, "bug"), case(2, "bug")], inline());
    let started = s
        .app(ops::BOTS_REPLAY, json!({"set": "notchling", "items": [2]}))
        .unwrap();
    assert_eq!(started["total"], 1);
    let id = started["id"].as_str().unwrap().to_string();
    let done = s.app(ops::BOTS_REPLAYS, json!({"id": id})).unwrap();
    assert_eq!(done["state"], "done");
    assert_eq!(done["passed"], 0);
    let c = &done["cases"][0];
    assert_eq!(c["issue"], 2);
    assert_eq!(c["passed"], false);
    assert_ne!(c["outcome"], "pass");
    assert_eq!(c["gates"]["g6"], json!(Gate::Fail));
    assert_eq!(c["blocked"], json!([]));
    let e = s
        .app(ops::BOTS_REPLAY, json!({"set": "notchling", "items": [9]}))
        .unwrap_err();
    assert_eq!(reason(e), "no_item");
}

struct Slow;

impl Write for Slow {
    fn write(&self, _request: WriteRequest) -> Result<WriteResult, BuildFailure> {
        std::thread::sleep(Duration::from_millis(400));
        Err(BuildFailure { reason: "slow" })
    }
}

#[test]
fn a_case_over_its_time_limit_is_cancelled() {
    let mut s = setup("slow", vec![case(1, "bug")], inline());
    for _ in 0..3 {
        s.host.fakes.budget.enqueue(Ok(BudgetResult {
            five_hour_share: 0.1,
            week_share: 0.2,
            bot_week_share: 0.05,
            resets_at: None,
        }));
    }
    *s.host.write.lock().unwrap() = Some(Arc::new(Slow));
    let host = Arc::new(Host {
        limit: Duration::from_millis(50),
        text: Mutex::new(s.host.text.lock().unwrap().clone()),
        fakes: s.host.fakes.clone(),
        diffs: s.host.diffs.clone(),
        ready: Mutex::new(true),
        write: Mutex::new(Some(Arc::new(Slow))),
        dir: s.dir.clone(),
    });
    s.replay = BotsReplay::new(
        s.r.ops.clone(),
        host,
        &s.dir,
        inline(),
        FakeClock::at(2_000_000),
    );
    let started = s
        .app(ops::BOTS_REPLAY, json!({"set": "notchling"}))
        .unwrap();
    let id = started["id"].as_str().unwrap().to_string();
    let done = s.app(ops::BOTS_REPLAYS, json!({"id": id})).unwrap();
    assert_eq!(done["cases"][0]["outcome"], "timeout");
    assert_eq!(done["passed"], 0);
}

type Held = Box<dyn FnOnce() + Send>;

#[test]
fn one_replay_runs_at_a_time() {
    let held: Arc<Mutex<Vec<Held>>> = Arc::new(Mutex::new(Vec::new()));
    let keep = held.clone();
    let spawn: Spawn = Arc::new(move |job| keep.lock().unwrap().push(job));
    let s = setup("busy", vec![case(1, "bug")], spawn);
    let first = s
        .app(ops::BOTS_REPLAY, json!({"set": "notchling"}))
        .unwrap();
    let id = first["id"].as_str().unwrap().to_string();
    let running = s.app(ops::BOTS_REPLAYS, json!({"id": id})).unwrap();
    assert_eq!(running["state"], "running");
    let e = s
        .app(ops::BOTS_REPLAY, json!({"set": "notchling"}))
        .unwrap_err();
    assert_eq!(reason(e), "busy");
    let job = held.lock().unwrap().pop().unwrap();
    job();
    let done = s.app(ops::BOTS_REPLAYS, json!({"id": id})).unwrap();
    assert_eq!(done["state"], "done");
    s.host.good_case();
    assert!(s.app(ops::BOTS_REPLAY, json!({"set": "notchling"})).is_ok());
}

#[test]
fn a_replay_without_a_writer_or_a_good_set_is_refused() {
    let s = setup("refuse", vec![case(1, "bug")], inline());
    *s.host.ready.lock().unwrap() = false;
    let e = s
        .app(ops::BOTS_REPLAY, json!({"set": "notchling"}))
        .unwrap_err();
    assert_eq!(reason(e), "no_builder");
    let e = s
        .agent(ops::BOTS_REPLAY, json!({"set": "notchling"}))
        .unwrap_err();
    assert_eq!(reason(e), "no_builder");
    *s.host.ready.lock().unwrap() = true;
    let e = s
        .app(ops::BOTS_REPLAY, json!({"set": "other"}))
        .unwrap_err();
    assert_eq!(reason(e), "no_set");
    let e = s.app(ops::BOTS_REPLAY, json!({"set": "../x"})).unwrap_err();
    assert_eq!(reason(e), "bad_name");
    let e = s.app(ops::BOTS_REPLAY, json!({})).unwrap_err();
    assert_eq!(reason(e), "bad_name");
    *s.host.text.lock().unwrap() = Some("{".into());
    let e = s
        .app(ops::BOTS_REPLAY, json!({"set": "notchling"}))
        .unwrap_err();
    assert_eq!(reason(e), "bad_set");
    let e = s
        .app(ops::BOTS_REPLAY, json!({"set": "notchling", "items": "1"}))
        .unwrap_err();
    assert_ne!(reason(e), "");
}

#[test]
fn an_agent_gets_a_card_and_nothing_runs_until_the_app_allows_it() {
    let s = setup("card", vec![case(1, "bug"), case(2, "bug")], inline());
    s.host.good_case();
    let opened = s
        .agent(ops::BOTS_REPLAY, json!({"set": "notchling", "items": [2]}))
        .unwrap();
    let id = opened["request"]["id"].as_str().unwrap().to_string();
    let row = s.r.c.consent.get_row(&id).unwrap();
    assert_eq!(row.kind, notchling_engine::consent::BOT_CHANGE);
    assert_eq!(row.change["action"], "replay");
    assert_eq!(row.change["set"], "notchling");
    assert_eq!(row.change["apply"]["op"], ops::BOTS_REPLAY);
    assert!(s.app(ops::BOTS_REPLAYS, json!({})).unwrap()["replays"]
        .as_array()
        .unwrap()
        .is_empty());
    let again = s
        .agent(ops::BOTS_REPLAY, json!({"set": "notchling", "items": [2]}))
        .unwrap();
    assert_eq!(again["request"]["id"], json!(id));
    let mut args = row.change["apply"]["args"].clone();
    args["consentId"] = json!(id);
    assert!(s.r.ops.claims(ops::BOTS_REPLAY, &args));
    let replay = s.replay.clone();
    let done =
        s.r.ops
            .apply(&app_caller(), ops::BOTS_REPLAY, &args, &move |a| {
                replay.call(&app_caller(), ops::BOTS_REPLAY, a)
            })
            .unwrap();
    assert_eq!(done["total"], 1);
    let run = s.app(ops::BOTS_REPLAYS, json!({"id": done["id"]})).unwrap();
    assert_eq!(run["cases"][0]["issue"], 2);
    assert_eq!(run["passed"], 1);
    let dry = s
        .agent(
            ops::BOTS_REPLAY,
            json!({"set": "notchling", "dryRun": true}),
        )
        .unwrap();
    assert_eq!(dry["dryRun"], true);
    assert_eq!(dry["op"], ops::BOTS_REPLAY);
}

#[test]
fn replays_are_scoped_to_the_callers_organization_and_a_restart_closes_a_running_one() {
    let s = setup("scope", vec![case(1, "bug")], inline());
    let store = ReplayStore::new(&s.dir);
    let run = |id: &str, org: &str, state| ReplayRun {
        id: id.into(),
        set: "notchling".into(),
        project: "p".into(),
        organization: org.into(),
        state,
        started_ms: 5,
        ended_ms: None,
        total: 1,
        cases: vec![],
        transport_calls: 0,
        reason: None,
    };
    store.save(&run("mine", "", RunState::Done));
    store.save(&run("theirs", "other-org", RunState::Done));
    let listed = s.agent(ops::BOTS_REPLAYS, json!({})).unwrap();
    let ids: Vec<&str> = listed["replays"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| r["id"].as_str().unwrap())
        .collect();
    assert_eq!(ids, ["mine"]);
    assert_eq!(
        reason(
            s.agent(ops::BOTS_REPLAYS, json!({"id": "theirs"}))
                .unwrap_err()
        ),
        "no_replay"
    );
    assert!(s.app(ops::BOTS_REPLAYS, json!({"id": "theirs"})).is_ok());
    assert!(s.agent(ops::BOTS_REPLAYS, json!({"id": 3})).is_err());
    store.save(&run("hung", "", RunState::Running));
    let again = BotsReplay::new(
        s.r.ops.clone(),
        s.host.clone(),
        &s.dir,
        inline(),
        FakeClock::at(9),
    );
    let hung = again
        .call(&app_caller(), ops::BOTS_REPLAYS, &json!({"id": "hung"}))
        .unwrap();
    assert_eq!(hung["state"], "failed");
    assert_eq!(hung["reason"], "restarted");
}

#[test]
fn the_switch_off_refuses_a_replay() {
    let s = setup("off", vec![case(1, "bug")], inline());
    s.r.switch.set(false);
    let e = s
        .app(ops::BOTS_REPLAY, json!({"set": "notchling"}))
        .unwrap_err();
    assert_eq!(e.code, notchling_local_api::ErrorCode::Forbidden);
}

#[test]
fn the_shipped_replay_set_is_valid() {
    let text = include_str!("../../../../tools/bots/replay/notchling.json");
    let set = ReplaySet::parse(text).expect("set");
    assert_eq!(set.set, "notchling");
    assert!((10..=20).contains(&set.cases.len()));
    for case in &set.cases {
        assert!(
            crate::bots_build_gates::SpecView::parse(&case.spec_text()).is_some(),
            "{}",
            case.issue
        );
        assert!(
            case.fix_files <= 15 && case.fix_lines <= 400,
            "{}",
            case.issue
        );
    }
}

#[test]
fn the_file_host_reads_a_set_from_the_data_folder_and_never_escapes_it() {
    let dir = std::env::temp_dir().join(format!("nl-replay-host-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("bots/replay")).unwrap();
    std::fs::write(dir.join("bots/replay/mine.json"), "{}").unwrap();
    let store = Arc::new(notchling_work::bots::BotStore::in_memory_for_tests());
    let host = crate::bots_replay_host::FileHost::new(store, dir.clone());
    assert_eq!(host.set_text("mine").as_deref(), Some("{}"));
    assert!(host.set_text("none").is_none());
    assert!(host.set_text("../mine").is_none());
    assert_eq!(host.ports("p").err(), Some(NoPorts::Builder));
    let _ = std::fs::remove_dir_all(&dir);
}

struct JwtKeys;

impl Keys for JwtKeys {
    fn check_upload(&self, _: &[&[u8]]) -> Result<(), Failure> {
        Ok(())
    }

    fn jwt(&self, _: &str, _: &str, _: &str, _: &str) -> Result<Zeroizing<String>, Failure> {
        Ok(Zeroizing::new(FAKE_JWT.to_string()))
    }
}

struct Never;

impl Preflights for Never {
    fn check(&self, _item: &notchling_work::bots::WorkItem, _repo: &str, _number: u64) -> Gate0 {
        Gate0::Ready
    }
}

impl CiRead for Never {
    fn ci(&self, _repo: &str, _sha: &str) -> Result<Ci, BuildFailure> {
        Ok(Ci::Green)
    }
}

struct ViaFile {
    host: Arc<Host>,
    files: FileHost,
}

impl ReplayHost for ViaFile {
    fn set_text(&self, name: &str) -> Option<String> {
        self.host.set_text(name)
    }

    fn ports(&self, project: &str) -> Result<ReplayPorts, NoPorts> {
        self.files.ports(project)
    }
}

#[test]
fn a_file_host_replay_publishes_only_to_the_recorder_never_to_the_real_write_transport() {
    let r = rig("via-file", true);
    r.app(
        ops::BOTS_INSTALL,
        json!({"template": "maintainer", "project": "p", "only": ["builder"]}),
    )
    .unwrap();
    let dir = std::env::temp_dir().join(format!("nl-replay-file-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    r.ops
        .store
        .set_project_repo(&ProjectRepo {
            project: "p".into(),
            repo: "o/r".into(),
            root: dir.to_string_lossy().into_owned(),
            trusted: Vec::new(),
        })
        .unwrap();
    let host = Host::new(&dir, Some(set_text(vec![case(1, "bug")])));
    host.good_case();
    let transport = Arc::new(FakeWrite::new("o/r"));
    let built = Arc::new(Mutex::new(0u32));
    let counted = built.clone();
    let source = host.clone();
    let real = transport.clone();
    let real_store = r.ops.store.clone();
    let builder: crate::bots_replay_host::ReplayBuilder = Arc::new(move |_store, outputs| {
        *counted.lock().unwrap() += 1;
        let wire: Arc<dyn WriteTransport> = real.clone();
        Arc::new(BuildParts {
            publish: Arc::new(RealPublish::new(
                real_store.clone(),
                AppClient::new(wire),
                Arc::new(JwtKeys),
                [
                    SwitchFlag::in_memory("bots", "Bots are off.", true),
                    SwitchFlag::in_memory("vault", "The vault is off.", true),
                ],
                std::env::temp_dir(),
                Arc::new(|| 1_800_000_000_000),
            )),
            checks: source.fakes.clone(),
            write: source.fakes.clone(),
            review: source.fakes.clone(),
            budget: source.fakes.clone(),
            preflight: Arc::new(Never),
            diffs: source.diffs.clone(),
            ci: Arc::new(Never),
            notices: Arc::new(NoBuildNotices),
            outputs: outputs.clone(),
            picks: BuildPicks {
                writer: pick("carbon"),
                step_up: pick("fable"),
            },
            clones: std::env::temp_dir().join("clones"),
            timing: BuildTiming::default(),
        })
    });
    let files = FileHost::new(r.ops.store.clone(), dir.clone()).with_builder(Some(builder));
    let replay = BotsReplay::new(
        r.ops.clone(),
        Arc::new(ViaFile {
            host: host.clone(),
            files,
        }),
        &dir,
        inline(),
        FakeClock::at(1_000_000),
    );
    let started = replay
        .call(
            &app_caller(),
            ops::BOTS_REPLAY,
            &json!({"set": "notchling"}),
        )
        .unwrap();
    let id = started["id"].as_str().unwrap().to_string();
    let done = replay
        .call(&app_caller(), ops::BOTS_REPLAYS, &json!({"id": id}))
        .unwrap();
    assert_eq!(done["passed"], 1, "{done}");
    assert_eq!(
        done["cases"][0]["blocked"],
        json!([
            "push",
            "draft_pr",
            "ready",
            "label:notchling:ready",
            "comment"
        ])
    );
    assert!(transport.calls().is_empty(), "{:?}", transport.calls());
    assert_eq!(transport.mints(), 0);
    assert!(*built.lock().unwrap() >= 2);
    let _ = std::fs::remove_dir_all(&dir);
}

struct Leaves {
    trees: PathBuf,
    inner: Arc<BuildFakes>,
}

impl Write for Leaves {
    fn write(&self, request: WriteRequest) -> Result<WriteResult, BuildFailure> {
        std::fs::create_dir_all(self.trees.join("bots/worktrees/w-1")).unwrap();
        self.inner.write(request)
    }
}

struct Rooted {
    host: Arc<Host>,
    trees: PathBuf,
}

impl ReplayHost for Rooted {
    fn set_text(&self, name: &str) -> Option<String> {
        self.host.set_text(name)
    }

    fn ports(&self, project: &str) -> Result<ReplayPorts, NoPorts> {
        self.host.ports(project).map(|mut ports| {
            ports.trees = Some(self.trees.clone());
            ports
        })
    }
}

#[test]
fn a_replay_keeps_its_worktrees_under_its_own_root_and_clears_them_when_it_ends() {
    let r = rig("own-root", true);
    r.app(
        ops::BOTS_INSTALL,
        json!({"template": "maintainer", "project": "p", "only": ["builder"]}),
    )
    .unwrap();
    let dir = std::env::temp_dir().join(format!("nl-replay-root-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let real = dir.join("bots/worktrees/w-9");
    std::fs::create_dir_all(&real).unwrap();
    let trees = crate::bots_replay_host::trees_root(&dir);
    assert_eq!(trees, dir.join("bots/replays/work/trees"));
    std::fs::create_dir_all(trees.join("stale")).unwrap();
    let host = Host::new(&dir, Some(set_text(vec![case(1, "bug")])));
    host.good_case();
    *host.write.lock().unwrap() = Some(Arc::new(Leaves {
        trees: trees.clone(),
        inner: host.fakes.clone(),
    }));
    let replay = BotsReplay::new(
        r.ops.clone(),
        Arc::new(Rooted {
            host: host.clone(),
            trees: trees.clone(),
        }),
        &dir,
        inline(),
        FakeClock::at(1_000_000),
    );
    let started = replay
        .call(
            &app_caller(),
            ops::BOTS_REPLAY,
            &json!({"set": "notchling"}),
        )
        .unwrap();
    let id = started["id"].as_str().unwrap().to_string();
    let done = replay
        .call(&app_caller(), ops::BOTS_REPLAYS, &json!({"id": id}))
        .unwrap();
    assert_eq!(done["passed"], 1, "{done}");
    assert!(!trees.exists());
    assert!(real.exists());
    let _ = std::fs::remove_dir_all(&dir);
}

fn fake_builder(source: Arc<Host>) -> crate::bots_replay_host::ReplayBuilder {
    Arc::new(move |_store, outputs| {
        Arc::new(BuildParts {
            publish: source.fakes.clone(),
            checks: source.fakes.clone(),
            write: source.fakes.clone(),
            review: source.fakes.clone(),
            budget: source.fakes.clone(),
            preflight: Arc::new(Never),
            diffs: source.diffs.clone(),
            ci: Arc::new(Never),
            notices: Arc::new(NoBuildNotices),
            outputs: outputs.clone(),
            picks: BuildPicks {
                writer: pick("carbon"),
                step_up: pick("fable"),
            },
            clones: std::env::temp_dir().join("clones"),
            timing: BuildTiming::default(),
        })
    })
}

#[test]
fn the_file_host_takes_the_root_of_the_sets_own_project() {
    let dir = std::env::temp_dir().join(format!("nl-replay-project-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let store = Arc::new(notchling_work::bots::BotStore::in_memory_for_tests());
    for (project, root) in [("a", "root-a"), ("b", "root-b")] {
        store
            .set_project_repo(&ProjectRepo {
                project: project.into(),
                repo: format!("o/{project}"),
                root: dir.join(root).to_string_lossy().into_owned(),
                trusted: Vec::new(),
            })
            .unwrap();
    }
    let source = Host::new(&dir, None);
    let host = FileHost::new(store, dir.clone()).with_builder(Some(fake_builder(source)));
    assert_eq!(host.ports("b").ok().unwrap().root, dir.join("root-b"));
    assert_eq!(host.ports("a").ok().unwrap().root, dir.join("root-a"));
    assert_eq!(host.ports("c").err(), Some(NoPorts::Project));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_replay_for_a_project_without_a_checkout_is_refused_with_its_own_reason() {
    let r = rig("no-project", true);
    r.app(
        ops::BOTS_INSTALL,
        json!({"template": "maintainer", "project": "p", "only": ["builder"]}),
    )
    .unwrap();
    let dir = std::env::temp_dir().join(format!("nl-replay-noproj-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    r.ops
        .store
        .set_project_repo(&ProjectRepo {
            project: "other".into(),
            repo: "o/other".into(),
            root: dir.to_string_lossy().into_owned(),
            trusted: Vec::new(),
        })
        .unwrap();
    let host = Host::new(&dir, Some(set_text(vec![case(1, "bug")])));
    let files = FileHost::new(r.ops.store.clone(), dir.clone())
        .with_builder(Some(fake_builder(host.clone())));
    let replay = BotsReplay::new(
        r.ops.clone(),
        Arc::new(ViaFile { host, files }),
        &dir,
        inline(),
        FakeClock::at(1_000_000),
    );
    let refused = replay
        .call(
            &app_caller(),
            ops::BOTS_REPLAY,
            &json!({"set": "notchling"}),
        )
        .unwrap_err();
    assert_eq!(reason(refused), "no_project");
    let _ = std::fs::remove_dir_all(&dir);
}
