use super::worker::{token, Marker};
use super::*;
use crate::cluster_testkit::{pair, Dir, FakeCalls, Opts, TestNode};
use crate::grant_broker::{GrantBroker, Link, Vault, GRANT_DELIVER};
use crate::grant_calls::{GrantCalls, Holder, NodeAsker, NodeLink};
use crate::vault_ops::{Looked, ReleaseFor, Released, Still};
use notchling_cluster::versions::FEATURE_VAULT_LIVE;
use notchling_cluster_net::MemNet;
use std::sync::atomic::{AtomicBool, Ordering};

const HALF_GONE: i64 = GRANT_TTL_MS / 2 - 60_000;

type Refusal = Arc<Mutex<Option<ApiError>>>;

type Meanwhile = Arc<Mutex<Option<Box<dyn Fn() + Send>>>>;

struct Wire {
    real: NodeLink,
    cut: Arc<AtomicBool>,
}

impl Link for Wire {
    fn call(&self, node: &NodeId, op: &str, args: Value) -> Result<Value, ApiError> {
        if op == GRANT_DELIVER && self.cut.load(Ordering::SeqCst) {
            return Err(ApiError::new(ErrorCode::Failed, "the line dropped"));
        }
        self.real.call(node, op, args)
    }
}

struct Says(Refusal, Meanwhile);

impl Vault for Says {
    fn lookup(&self, names: &[String]) -> Result<Vec<Looked>, ApiError> {
        Ok(names
            .iter()
            .map(|_| Looked {
                exists: true,
                asks: false,
            })
            .collect())
    }

    fn release(
        &self,
        _who: &ReleaseFor,
        names: &[String],
        _still: &Still<'_>,
    ) -> Result<Released, ApiError> {
        if let Some(then) = self.1.lock().unwrap().as_ref() {
            then();
        }
        if let Some(why) = self.0.lock().unwrap().clone() {
            return Err(why);
        }
        let values = names
            .iter()
            .map(|name| {
                let env = BTreeMap::from([("TOKEN".to_string(), "NL-MARKER-8".to_string())]);
                let value = notchling_cluster::grants::encode_env(&env).expect("env");
                (token(name), value)
            })
            .collect();
        Ok(Released {
            values,
            ..Default::default()
        })
    }
}

struct Two {
    refusal: Refusal,
    meanwhile: Meanwhile,
    cut: Arc<AtomicBool>,
    at_vault: Arc<Fake>,
    uses: Arc<GrantUse>,
    store: Arc<GrantStore>,
    _dir: Dir,
    home: TestNode,
    _worker: TestNode,
}

impl Two {
    fn new() -> Two {
        let dir = Dir::new("grant-refresh");
        let store = Arc::new(GrantStore::new(dir.path()));
        let (here, at_vault) = (Arc::new(Fake::default()), Arc::new(Fake::default()));
        let (from_home, from_worker) = (Holder::default(), Holder::default());
        let uses = Arc::new(GrantUse::new(
            store.clone(),
            (
                Arc::new(TailMasks::new()),
                Arc::new(GrantMarks::new(dir.path())),
                Arc::new(JobRoots::new()),
            ),
            here.clone(),
            (Arc::new(NodeAsker::new(from_worker.clone())), here.clone()),
            (Arc::new(Tree::default()), Arc::new(real_now)),
        ));
        let (refusal, meanwhile) = (Refusal::default(), Meanwhile::default());
        let cut = Arc::new(AtomicBool::new(false));
        let marker = Arc::new(Marker);
        let broker = Arc::new(GrantBroker::new(
            (
                Arc::new(Says(refusal.clone(), meanwhile.clone())),
                Arc::new(Wire {
                    real: NodeLink::new(from_home.clone()),
                    cut: cut.clone(),
                }),
                marker.clone(),
            ),
            marker,
            at_vault.clone(),
            Arc::new(real_now),
        ));
        let mut vault_side = Opts::named("vault");
        vault_side.local = Some(Arc::new(GrantCalls::new(
            Arc::new(FakeCalls::default()),
            broker,
        )));
        let mut worker_side = Opts::named("worker");
        worker_side.local = Some(Arc::new(UseCalls::new(
            Arc::new(FakeCalls::default()),
            uses.clone(),
        )));
        let (home, worker) = pair(&MemNet::new(), vault_side, worker_side);
        assert!(from_home.set(home.node.clone()).is_ok());
        assert!(from_worker.set(worker.node.clone()).is_ok());
        let state = state_of(&home.id(), &worker.id());
        *here.state.lock().unwrap() = Some(state.clone());
        *here.me.lock().unwrap() = Some(worker.id());
        *at_vault.state.lock().unwrap() = Some(state);
        *at_vault.me.lock().unwrap() = Some(home.id());
        Two {
            refusal,
            meanwhile,
            cut,
            at_vault,
            uses,
            store,
            _dir: dir,
            home,
            _worker: worker,
        }
    }

    fn yes(&self, live: bool, life_ms: i64) {
        let mut args = deliver_args(JOB, "api-key", "API_TOKEN", "NL-MARKER-1");
        args["expiresMs"] = json!(real_now() + life_ms);
        if live {
            args["live"] = json!(true);
        }
        let origin = Origin {
            node: self.home.id(),
            tier: OriginTier::Node,
        };
        self.uses.deliver(&origin, &args).expect("stored");
    }

    fn live_run(&self) -> Result<Vec<GrantFile>, ApiError> {
        self.uses.fetch(
            (JOB, &self.home.id()),
            &["api-key".to_string()],
            ("/work".to_string(), "serve".to_string()),
            true,
        )
    }

    fn ends_in(&self, live: bool) -> Option<i64> {
        let now = real_now();
        let held = self.store.get(JOB, "api-key", now).expect("readable")?;
        held.end(live).map(|end| end - now)
    }

    fn uses_the_held_yes(&self) {
        self.live_run().expect("the yes is still valid");
        assert!(self.ends_in(true).expect("a live yes") <= HALF_GONE);
    }

    fn refuses(&self, reason: &str) {
        let why = ApiError::new(ErrorCode::NeedsApproval, "Not this time.").with_reason(reason);
        *self.refusal.lock().unwrap() = Some(why);
    }
}

fn state_of(vault: &NodeId, worker: &NodeId) -> ClusterState {
    let mut state = cluster("vault", &[]);
    state.vault = vault.clone();
    state.home = vault.clone();
    state.term.node = vault.clone();
    for (name, id) in [("vault", vault), ("worker", worker)] {
        let mut found = member(name);
        found.id = id.clone();
        state.members.insert(id.clone(), found);
    }
    let mut running = job(JOB, "worker", JobState::Running);
    running.spec.node = worker.clone();
    state.jobs.insert(running.id.clone(), running);
    state
}

fn vault_reports(rig: &Rig, live: bool) {
    let mut versions = crate::cluster_versions::own();
    if !live {
        versions
            .features
            .retain(|feature| feature != FEATURE_VAULT_LIVE);
    }
    change(&rig.fake, |state| {
        let found = state.members.get_mut(&id("vault")).expect("the vault");
        found.versions = Some(versions);
    });
}

fn run_of(rig: &Rig, live: bool) -> Result<Vec<GrantFile>, ApiError> {
    rig.uses.fetch(
        (JOB, &id("vault")),
        &["api-key".to_string()],
        ("/work".to_string(), "serve".to_string()),
        live,
    )
}

fn asked(rig: &Rig) -> usize {
    rig.fake.asked.lock().unwrap().len()
}

#[test]
fn a_vault_machine_too_old_for_live_runs_is_never_asked_for_one() {
    let rig = rig();
    vault_reports(&rig, false);
    for _ in 0..2 {
        let refused = run_of(&rig, true).expect_err("it can't say yes to a live run");
        assert_eq!(refused.message, notchling_locale::vault::needs_newer());
    }
    assert_eq!(asked(&rig), 0, "each ask would show a card");
    run_of(&rig, false).expect_err("nothing was delivered");
    assert_eq!(asked(&rig), 1, "a normal run still asks");
    vault_reports(&rig, true);
    run_of(&rig, true).expect_err("nothing was delivered");
    assert_eq!(asked(&rig), 2, "an updated machine is asked again");
}

#[test]
fn a_held_live_yes_is_not_refreshed_from_a_vault_machine_too_old_for_it() {
    let rig = rig();
    vault_reports(&rig, false);
    let held = GrantFile {
        job: JOB.to_string(),
        name: "api-key".to_string(),
        expires_ms: real_now() + HALF_GONE,
        live_ms: None,
        normal_ms: None,
        value: GrantValue::new(env_json("API_TOKEN", "NL-MARKER-1")),
    };
    let end = real_now() + HALF_GONE;
    rig.store
        .put(&held.ending(Some(end), None).expect("an end"))
        .expect("stored");
    run_of(&rig, true).expect("the yes is still valid");
    assert_eq!(asked(&rig), 0);
}

#[test]
fn a_refresh_between_two_machines_delivers_a_new_grant() {
    let two = Two::new();
    two.yes(true, HALF_GONE);
    two.live_run().expect("refreshed");
    assert!(two.ends_in(true).expect("a live yes") > HALF_GONE);
}

#[test]
fn a_refresh_the_vault_would_ask_about_uses_the_yes_held_here() {
    let two = Two::new();
    two.yes(true, HALF_GONE);
    two.refuses("would_ask");
    two.uses_the_held_yes();
}

#[test]
fn a_refresh_the_vault_denies_stops_the_run_and_takes_that_yes() {
    let two = Two::new();
    two.yes(false, GRANT_TTL_MS);
    two.yes(true, HALF_GONE);
    two.refuses("denied");
    let stopped = two.live_run().expect_err("denied");
    assert_eq!(reason_of(&stopped), Some(DENIED));
    assert_eq!(two.ends_in(true), None, "the denied yes is gone");
    assert!(two.ends_in(false).is_some(), "the other kind stays");
}

#[test]
fn a_refresh_while_another_machine_is_primary_uses_the_yes_held_here() {
    let two = Two::new();
    two.yes(true, HALF_GONE);
    change(&two.at_vault, |state| state.home = id("other"));
    two.uses_the_held_yes();
}

fn change(view: &Fake, with: impl FnOnce(&mut ClusterState)) {
    with(view.state.lock().unwrap().as_mut().expect("a state"));
}

#[test]
fn a_refresh_that_cannot_be_delivered_uses_the_yes_held_here() {
    let two = Two::new();
    two.yes(true, HALF_GONE);
    two.cut.store(true, Ordering::SeqCst);
    two.uses_the_held_yes();
}

#[test]
fn a_refresh_the_vault_stops_being_primary_under_uses_the_yes_held_here() {
    let two = Two::new();
    two.yes(true, HALF_GONE);
    let view = two.at_vault.clone();
    *two.meanwhile.lock().unwrap() = Some(Box::new(move || {
        change(&view, |state| state.home = id("other"));
    }));
    two.uses_the_held_yes();
}

#[test]
fn a_refresh_sent_to_a_machine_that_no_longer_holds_the_vault_uses_the_yes_held_here() {
    let two = Two::new();
    two.yes(true, HALF_GONE);
    change(&two.at_vault, |state| state.vault = id("other"));
    two.uses_the_held_yes();
}

#[test]
fn a_refresh_for_a_secret_no_longer_allowed_there_stops_the_run() {
    let two = Two::new();
    two.yes(true, HALF_GONE);
    change(&two.at_vault, |state| {
        for found in state.members.values_mut() {
            found.secrets = Default::default();
        }
    });
    two.live_run().expect_err("not allowed now");
}

#[test]
fn a_first_live_run_still_fails_while_another_machine_is_primary() {
    let two = Two::new();
    change(&two.at_vault, |state| state.home = id("other"));
    let stopped = two.live_run().expect_err("nothing is held");
    assert!(stopped.message.contains("waiting for"), "{stopped:?}");
}
