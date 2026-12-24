use super::{Board, DeliveryGateOps, GateSweep};
use crate::bots_loop::Sweep;
use crate::delivery_train::rig_tests::{config_text_at, rig, Rig};
use crate::op_group::OpGroup;
use notchling_local_api::{ops, Tier};
use notchling_work::delivery::config::Config;
use notchling_work::delivery::model::FileChange;
use notchling_work::delivery::train::gates::{
    Changes, GatePost, GatePull, Gates, Open, Reserved, Seen, Standings,
};
use notchling_work::delivery::train::host::HostError;
use notchling_work::github::Repo;
use serde_json::{json, Value};
use std::collections::BTreeSet;
use std::sync::{Arc, Mutex};

const MAIN: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";

#[derive(Default)]
struct Seen_ {
    pulls: Vec<GatePull>,
    posted: BTreeSet<u64>,
    posts: Vec<GatePost>,
    opens: u32,
    standings: u32,
    path: String,
}

#[derive(Default)]
struct FakeGates {
    inner: Mutex<Seen_>,
}

impl FakeGates {
    fn new(numbers: &[u64], path: &str) -> Arc<FakeGates> {
        let gates = FakeGates::default();
        {
            let mut inner = gates.inner.lock().expect("lock");
            inner.path = path.to_string();
            inner.pulls = numbers
                .iter()
                .map(|n| GatePull {
                    number: *n,
                    head: format!("{n:040x}"),
                    draft: false,
                    branch: String::new(),
                    author: String::new(),
                    created: None,
                })
                .collect();
        }
        Arc::new(gates)
    }

    fn with<R>(&self, f: impl FnOnce(&mut Seen_) -> R) -> R {
        f(&mut self.inner.lock().expect("lock"))
    }
}

impl Gates for FakeGates {
    fn open(&self, _: &Repo, _: &Config) -> Result<Open, HostError> {
        self.with(|s| {
            s.opens += 1;
            Ok(Open {
                main: MAIN.to_string(),
                pulls: s.pulls.clone(),
            })
        })
    }

    fn standing(
        &self,
        _: &Repo,
        _: &Config,
        _: &str,
        pulls: &[GatePull],
    ) -> Result<Standings, HostError> {
        self.with(|s| {
            s.standings += 1;
            Ok(pulls
                .iter()
                .map(|p| {
                    let seen = if s.posted.contains(&p.number) {
                        Seen::Posted("T1".into())
                    } else {
                        Seen::Missing("gate_verdict_missing".into())
                    };
                    (p.number, Ok(seen))
                })
                .collect())
        })
    }

    fn facts(
        &self,
        _: &Repo,
        _: &GatePull,
        _: &str,
        changes: &Changes,
        _: Reserved,
    ) -> Result<notchling_work::delivery::evidence::Facts, HostError> {
        let paths: Vec<&str> = changes.files.iter().map(|f| f.path.as_str()).collect();
        Ok(notchling_work::delivery::evidence::Facts {
            trusted_author: true,
            ..notchling_work::delivery::evidence::wired(&paths)
        })
    }

    fn changes(&self, _: &Repo, _: u64, _: &str) -> Result<Changes, HostError> {
        let path = self.with(|s| s.path.clone());
        Ok(Changes {
            commits: 1,
            files: vec![FileChange {
                path,
                previous: None,
                added: false,
                removed: false,
                weakened: false,
                lines: 5,
            }],
            cut: false,
        })
    }

    fn post(&self, _: &Repo, post: &GatePost) -> Result<(), HostError> {
        self.with(|s| {
            s.posted.insert(post.number);
            s.posts.push(post.clone());
        });
        Ok(())
    }
}

struct Setup {
    rig: Rig,
    gates: Arc<FakeGates>,
    board: Arc<Board>,
    sweep: GateSweep,
}

fn setup(tag: &str, path: &str) -> Setup {
    let rig = rig(tag, Vec::new(), 3);
    let gates = FakeGates::new(&[1, 2], path);
    let board = Arc::new(Board::default());
    let sweep = GateSweep::new(rig.train.clone(), gates.clone(), board.clone());
    Setup {
        rig,
        gates,
        board,
        sweep,
    }
}

fn status(s: &Setup, args: Value) -> Value {
    DeliveryGateOps::new(s.rig.train.clone(), s.board.clone())
        .status(&args)
        .expect("status")
}

#[test]
fn the_gate_is_asked_for_nothing_while_the_train_switch_is_off() {
    let s = setup("gate-off", "docs/a.md");
    s.sweep.sweep(0);
    assert_eq!(s.gates.with(|g| g.opens), 0);
    assert!(s.gates.with(|g| g.posts.is_empty()));
    let reply = status(&s, json!({}));
    assert_eq!(reply["on"], false);
    assert_eq!(reply["projects"], json!([]));
    assert!(reply["hint"].is_string());
}

#[test]
fn with_the_switch_on_each_open_head_gets_one_gate_and_the_next_pass_skips_it() {
    let s = setup("gate-on", "docs/a.md");
    s.rig.train.switch().set(true);
    s.sweep.sweep(0);
    let posts = s.gates.with(|g| g.posts.clone());
    assert_eq!(posts.len(), 2);
    assert_eq!(posts[0].tier.name(), "T1");
    assert_eq!(posts[0].branch, "main");
    s.sweep.sweep(0);
    assert_eq!(s.gates.with(|g| g.posts.len()), 2);
    assert_eq!(s.gates.with(|g| g.standings), 1);
    assert_eq!(s.gates.with(|g| g.opens), 2);
    let reply = status(&s, json!({}));
    let row = &reply["projects"][0];
    assert_eq!(row["project"], "octo/hello");
    assert_eq!(row["main"], MAIN);
    assert_eq!(row["prs"][0]["pr"], 1);
    assert_eq!(row["prs"][0]["tier"], "T1");
    assert_eq!(row["prs"][0]["posted"], true);
    assert_eq!(row["prs"][0]["reason"], "already_posted");
    assert_eq!(row["postedNow"], 0);
}

fn with_app(text: &str) -> String {
    let mut value: Value = serde_json::from_str(text).expect("json");
    value["deliveryAppId"] = json!("4242");
    value["deliveryAppKey"] = json!("notchling-agents");
    value.to_string()
}

#[test]
fn a_t0_change_is_never_posted_as_success_without_evidence() {
    let s = setup("gate-never-success", "docs/a.md");
    s.rig.train.switch().set(true);
    s.sweep.sweep(0);
    let posts = s.gates.with(|g| g.posts.clone());
    assert_eq!(posts.len(), 2);
    assert!(posts.iter().all(|p| !p.merge));
    let reply = status(&s, json!({}));
    assert_eq!(reply["projects"][0]["prs"][0]["merges"], false);
}

#[test]
fn the_gate_is_pinned_only_while_the_project_names_its_app_id() {
    let s = setup("gate-pin", "docs/a.md");
    s.rig.train.switch().set(true);
    let repo = Repo::parse("octo/hello").expect("repo");
    s.sweep.pass(&repo);
    assert!(!s.rig.train.gate_pinned("octo/hello"));
    *s.rig.source.config.lock().expect("lock") = Some(with_app(&config_text_at(3, 1)));
    s.sweep.pass(&repo);
    assert!(s.rig.train.gate_pinned("octo/hello"));
    let (config, _) = s.rig.train.config_text(&repo).expect("config");
    let policy = s.rig.train.gate_policy(&repo, &config);
    assert!(policy.conditions.gate_pinned);
    assert!(!policy.conditions.merge_switch_on);
    assert!(!policy.conditions.shadow_compared);
    *s.rig.source.config.lock().expect("lock") = Some(config_text_at(3, 1));
    s.sweep.pass(&repo);
    assert!(!s.rig.train.gate_pinned("octo/hello"));
}

#[test]
fn the_merge_switch_shows_in_the_policy_and_phase_one_stays_at_ask() {
    let s = setup("gate-policy", "docs/a.md");
    let repo = Repo::parse("octo/hello").expect("repo");
    s.rig.train.merge_switch("octo/hello").set(true);
    let (config, _) = s.rig.train.config_text(&repo).expect("config");
    let policy = s.rig.train.gate_policy(&repo, &config);
    assert!(policy.conditions.merge_switch_on);
    assert_eq!(policy.level, notchling_work::delivery::autonomy::Level::Ask);
}

#[test]
fn a_floor_path_is_posted_as_t2() {
    let s = setup("gate-t2", ".github/workflows/x.yml");
    s.rig.train.switch().set(true);
    s.sweep.sweep(0);
    assert_eq!(s.gates.with(|g| g.posts[0].tier.name()), "T2");
}

#[test]
fn phase_zero_posts_nothing_and_status_says_why() {
    let s = setup("gate-phase0", "docs/a.md");
    *s.rig.source.config.lock().expect("lock") = Some(config_text_at(3, 0));
    s.rig.train.switch().set(true);
    s.sweep.sweep(0);
    assert!(s.gates.with(|g| g.posts.is_empty()));
    assert_eq!(s.gates.with(|g| g.opens), 0);
    let reply = status(&s, json!({"project": "octo/hello"}));
    assert!(reply["projects"][0]["error"]
        .as_str()
        .is_some_and(|e| e.contains("phase 0")));
}

#[test]
fn a_missing_config_is_reported_and_nothing_is_posted() {
    let s = setup("gate-noconfig", "docs/a.md");
    *s.rig.source.config.lock().expect("lock") = None;
    s.rig.train.switch().set(true);
    s.sweep.sweep(0);
    assert!(s.gates.with(|g| g.posts.is_empty()));
    let reply = status(&s, json!({}));
    assert!(reply["projects"][0]["error"].is_string());
}

#[test]
fn the_gate_never_touches_the_trains_host() {
    let s = setup("gate-apart", "docs/a.md");
    s.rig.train.switch().set(true);
    s.sweep.sweep(0);
    assert_eq!(s.rig.host.with(|h| h.calls), 0);
    assert!(s
        .rig
        .host
        .with(|h| h.landed.is_empty() && h.ejected.is_empty()));
}

#[test]
fn status_is_an_agent_read_and_names_only_projects_it_knows() {
    let s = setup("gate-spec", "docs/a.md");
    let group = DeliveryGateOps::new(s.rig.train.clone(), s.board.clone());
    assert_eq!(
        group.spec(ops::DELIVERY_GATE_STATUS).expect("spec").tier,
        Tier::Agent
    );
    assert!(group.spec(ops::DELIVERY_TRAIN_STATUS).is_none());
    assert!(group.status(&json!({"project": "nobody"})).is_err());
    let other = group
        .status(&json!({"project": "octo/other"}))
        .expect("other");
    assert_eq!(other["projects"], json!([]));
}

#[test]
fn an_app_id_that_is_zero_or_too_large_does_not_pin_the_gate() {
    let s = setup("gate-pin-bad-id", "docs/a.md");
    s.rig.train.switch().set(true);
    let repo = Repo::parse("octo/hello").expect("repo");
    for bad in ["0", "000", "99999999999999999999"] {
        let mut value: Value = serde_json::from_str(&config_text_at(3, 1)).expect("json");
        value["deliveryAppId"] = json!(bad);
        value["deliveryAppKey"] = json!("notchling-agents");
        *s.rig.source.config.lock().expect("lock") = Some(value.to_string());
        s.rig.train.pin_gate("octo/hello");
        s.sweep.pass(&repo);
        assert!(!s.rig.train.gate_pinned("octo/hello"), "{bad}");
    }
}

#[test]
fn a_broken_config_clears_the_pin() {
    let s = setup("gate-pin-broken", "docs/a.md");
    s.rig.train.switch().set(true);
    let repo = Repo::parse("octo/hello").expect("repo");
    *s.rig.source.config.lock().expect("lock") = Some(with_app(&config_text_at(3, 1)));
    s.sweep.pass(&repo);
    assert!(s.rig.train.gate_pinned("octo/hello"));
    *s.rig.source.config.lock().expect("lock") = Some("not json".to_string());
    let pass = s.sweep.pass(&repo);
    assert!(pass.error.is_some());
    assert!(!s.rig.train.gate_pinned("octo/hello"));
}

#[test]
fn passes_over_one_project_run_one_at_a_time() {
    let s = Arc::new(setup("gate-one-lock", "docs/a.md"));
    s.rig.train.switch().set(true);
    let repo = Repo::parse("octo/hello").expect("repo");
    let runs: Vec<_> = (0..4)
        .map(|_| {
            let s = s.clone();
            let repo = repo.clone();
            std::thread::spawn(move || s.sweep.pass(&repo))
        })
        .collect();
    for run in runs {
        run.join().expect("pass");
    }
    assert_eq!(s.gates.with(|g| g.posts.len()), 2);
}
