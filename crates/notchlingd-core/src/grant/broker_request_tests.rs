use super::*;

fn request_rig(home_is_vault: bool) -> (Arc<Fake>, Member, Job) {
    let fake = Arc::new(Fake::default());
    fake.expect("api-key", true);
    let vault = member("vault-mac");
    let other = member("home");
    let w = worker(&["api-key"]);
    let job = job_on(&w, &["api-key"], JobState::Running);
    let home = if home_is_vault { &vault } else { &other };
    let state = cluster(home, &vault, &w, job.clone());
    fake.with(|i| {
        i.state = Some(state);
        i.me = Some(vault.id.clone());
    });
    (fake, w, job)
}

fn origin(member: &Member) -> Origin {
    Origin {
        node: member.id.clone(),
        tier: OriginTier::Agent,
    }
}

fn request_args(job: &Job) -> Value {
    json!({
        "job": job.id,
        "names": ["api-key"],
        "command": "make deploy",
        "folder": "/work",
    })
}

#[test]
fn a_request_from_the_jobs_own_node_is_released_when_the_vault_is_primary() {
    let (fake, w, job) = request_rig(true);
    let out = broker(&fake)
        .request(&origin(&w), &request_args(&job))
        .expect("granted");
    assert_eq!(out["delivered"], json!(["api-key"]));
    assert_eq!(fake.with(|i| i.releases), 1);
}

#[test]
fn a_request_for_a_live_run_reaches_the_approval_as_live() {
    let (fake, w, job) = request_rig(true);
    let mut args = request_args(&job);
    broker(&fake).request(&origin(&w), &args).expect("granted");
    args["live"] = json!(true);
    broker(&fake).request(&origin(&w), &args).expect("granted");
    assert_eq!(fake.with(|i| i.released_live.clone()), [false, true]);
    args["quiet"] = json!(true);
    broker(&fake).request(&origin(&w), &args).expect("granted");
    assert_eq!(
        fake.with(|i| i.released_quiet.clone()),
        [false, false, true]
    );
}

fn sent(fake: &Arc<Fake>, op: &str) -> Vec<Value> {
    fake.with(|i| i.sends.clone())
        .iter()
        .filter(|send| send.0.ends_with(op))
        .map(|send| serde_json::from_str(&send.1).expect("sent args"))
        .collect()
}

#[test]
fn a_live_request_says_so_in_every_delivery_and_in_the_reply() {
    let (fake, w, job) = request_rig(true);
    let mut args = request_args(&job);
    let plain = broker(&fake).request(&origin(&w), &args).expect("granted");
    args["live"] = json!(true);
    let live = broker(&fake).request(&origin(&w), &args).expect("granted");
    assert!(plain.get("live").is_none(), "{plain}");
    assert_eq!(live["live"], true);
    let delivered = sent(&fake, GRANT_DELIVER);
    assert!(delivered[0].get("live").is_none());
    assert_eq!(delivered[1]["live"], true);
}

fn two_names(held: &[&str]) -> (Arc<Fake>, ErrorCode) {
    let fake = Arc::new(Fake::default());
    fake.expect("api-key", false);
    fake.expect("db-pass", false);
    fake.with(|i| i.fail_after = Some((GRANT_DELIVER, 1)));
    let vault = member("vault-mac");
    let w = worker(&["api-key", "db-pass"]);
    let job = job_on(&w, &["api-key", "db-pass"], JobState::Running);
    let state = cluster(&vault, &vault, &w, job.clone());
    fake.with(|i| {
        i.state = Some(state);
        i.me = Some(vault.id.clone());
    });
    let mut args = request_args(&job);
    args["names"] = json!(["api-key", "db-pass"]);
    args["held"] = json!(held);
    let failed = broker(&fake)
        .request(&origin(&w), &args)
        .expect_err("the second delivery is lost");
    (fake, failed.code)
}

#[test]
fn a_failed_refresh_leaves_what_the_machine_already_held() {
    let (fake, code) = two_names(&["api-key"]);
    assert_eq!(code, ErrorCode::Failed);
    let revoked = sent(&fake, GRANT_REVOKE);
    assert_eq!(revoked.len(), 1);
    assert_eq!(revoked[0]["names"], json!(["db-pass"]));
    let (fake, _) = two_names(&["api-key", "db-pass"]);
    assert_eq!(sent(&fake, GRANT_REVOKE), Vec::<Value>::new());
}

type Then = fn(&mut ClusterState, &NodeId);

fn taken_back(held: &[&str], then: Then) -> Vec<Value> {
    taken_back_after(None, held, then)
}

fn taken_back_after(lost: Option<usize>, held: &[&str], then: Then) -> Vec<Value> {
    let fake = Arc::new(Fake::default());
    fake.expect("api-key", false);
    fake.expect("db-pass", false);
    let vault = member("vault-mac");
    let w = worker(&["api-key", "db-pass"]);
    let job = job_on(&w, &["api-key", "db-pass"], JobState::Running);
    let state = cluster(&vault, &vault, &w, job.clone());
    let at = w.id.clone();
    fake.with(|i| {
        i.state = Some(state);
        i.me = Some(vault.id.clone());
        i.fail_after = lost.map(|sent| (GRANT_DELIVER, sent));
        i.after_send = Some(Box::new(move |f| {
            f.with(|i| {
                if let Some(state) = i.state.as_mut() {
                    then(state, &at);
                }
            })
        }));
    });
    let mut args = request_args(&job);
    args["names"] = json!(["api-key", "db-pass"]);
    args["held"] = json!(held);
    broker(&fake)
        .request(&origin(&w), &args)
        .expect_err("it stops before the second delivery");
    assert_eq!(sent(&fake, GRANT_DELIVER).len(), 1);
    sent(&fake, GRANT_REVOKE)
        .iter()
        .map(|call| call["names"].clone())
        .collect()
}

fn allow_only(state: &mut ClusterState, node: &NodeId, names: &[&str]) {
    let found = state.members.get_mut(node).expect("the worker");
    found.secrets = worker(names).secrets;
}

const BOTH: [&str; 2] = ["api-key", "db-pass"];

#[test]
fn permission_lost_midway_takes_back_what_was_delivered_and_what_was_held() {
    let lost = |state: &mut ClusterState, node: &NodeId| allow_only(state, node, &[]);
    assert_eq!(taken_back(&[], lost), [json!(["api-key"])]);
    assert_eq!(taken_back(&BOTH, lost), [json!(BOTH)]);
}

#[test]
fn permission_lost_for_one_secret_leaves_the_held_yes_of_the_other() {
    let lost = |state: &mut ClusterState, node: &NodeId| allow_only(state, node, &["api-key"]);
    assert_eq!(taken_back(&BOTH, lost), [json!(["db-pass"])]);
    assert_eq!(taken_back(&["db-pass"], lost), [json!(BOTH)]);
    assert_eq!(
        taken_back_after(Some(0), &BOTH, lost),
        [json!(["db-pass"])],
        "the delivery itself failed"
    );
}

#[test]
fn a_primary_that_moves_midway_leaves_every_held_yes() {
    let moved = |state: &mut ClusterState, _: &NodeId| state.home = id("other");
    assert_eq!(taken_back(&BOTH, moved), Vec::<Value>::new());
    assert_eq!(taken_back(&["db-pass"], moved), [json!(["api-key"])]);
}

fn refused_refresh(saved: &[&str], primary: bool) -> (Arc<Fake>, Vec<Value>) {
    let fake = Arc::new(Fake::default());
    for name in saved {
        fake.expect(name, false);
    }
    let vault = member("vault-mac");
    let w = worker(&["api-key", "db-pass"]);
    let job = job_on(&w, &["api-key", "db-pass"], JobState::Running);
    let mut state = cluster(&vault, &vault, &w, job.clone());
    if !primary {
        state.home = id("other");
    }
    fake.with(|i| {
        i.state = Some(state);
        i.me = Some(vault.id.clone());
    });
    let mut args = request_args(&job);
    args["names"] = json!(["api-key", "db-pass"]);
    args["held"] = json!(["api-key", "db-pass"]);
    let _ = broker(&fake).request(&origin(&w), &args);
    let revoked = sent(&fake, GRANT_REVOKE)
        .iter()
        .map(|call| call["names"].clone())
        .collect();
    (fake, revoked)
}

#[test]
fn deleted_secrets_are_each_logged_and_their_yes_is_taken_back() {
    let (fake, revoked) = refused_refresh(&["kept"], true);
    assert_eq!(revoked, [json!(["api-key", "db-pass"])]);
    let refusals = fake.log().iter().filter(|l| l.contains("refused")).count();
    assert_eq!(refusals, 2, "{:?}", fake.log());
    let (_, revoked) = refused_refresh(&["kept", "db-pass"], true);
    assert_eq!(revoked, [json!(["api-key"])]);
}

#[test]
fn an_empty_vault_or_another_primary_takes_no_yes_back() {
    assert_eq!(refused_refresh(&[], true).1, Vec::<Value>::new());
    assert_eq!(refused_refresh(&["kept"], false).1, Vec::<Value>::new());
}

#[test]
fn only_names_of_the_request_are_taken_back() {
    let ended = |state: &mut ClusterState, _: &NodeId| state.jobs.clear();
    let held = ["api-key", "never-asked-for"];
    assert_eq!(taken_back(&held, ended), [json!(["api-key"])]);
}

#[test]
fn a_refused_refresh_takes_back_the_yes_for_a_secret_the_machine_lost() {
    let fake = Arc::new(Fake::default());
    fake.expect("api-key", false);
    fake.expect("db-pass", false);
    let vault = member("vault-mac");
    let w = worker(&BOTH);
    let job = job_on(&w, &BOTH, JobState::Running);
    let mut args = request_args(&job);
    args["names"] = json!(BOTH);
    args["held"] = json!(BOTH);
    fake.with(|i| {
        i.state = Some(cluster(&vault, &vault, &w, job.clone()));
        i.me = Some(vault.id.clone());
    });
    fake.with(|i| allow_only(i.state.as_mut().expect("a state"), &w.id, &["api-key"]));
    let refused = broker(&fake).request(&origin(&w), &args);
    assert_eq!(refused.unwrap_err().code, ErrorCode::Forbidden);
    assert_eq!(sent(&fake, GRANT_DELIVER), Vec::<Value>::new());
    let gone = sent(&fake, GRANT_REVOKE);
    assert_eq!(gone.len(), 1);
    assert_eq!(gone[0]["names"], json!(["db-pass"]));
}

#[test]
fn a_job_or_a_machine_that_ends_midway_takes_back_every_yes() {
    let ended = |state: &mut ClusterState, _: &NodeId| state.jobs.clear();
    assert_eq!(taken_back(&BOTH, ended), [json!(BOTH)]);
    let removed = |state: &mut ClusterState, node: &NodeId| {
        state.members.remove(node);
    };
    assert_eq!(taken_back(&BOTH, removed), [json!(BOTH)]);
}

#[test]
fn a_request_waits_while_another_node_is_primary() {
    let (fake, w, job) = request_rig(false);
    let out = broker(&fake)
        .request(&origin(&w), &request_args(&job))
        .expect("waits");
    assert!(out["waiting"].as_str().is_some());
    assert_eq!(
        fake.with(|i| (i.lookups, i.releases, i.sends.len())),
        (0, 0, 0)
    );
}

#[test]
fn a_request_for_another_nodes_job_reads_nothing() {
    let (fake, _w, job) = request_rig(true);
    let stranger = member("stranger");
    let e = broker(&fake)
        .request(&origin(&stranger), &request_args(&job))
        .expect_err("refused");
    assert_eq!(e.code, ErrorCode::Forbidden);
    assert_eq!(
        fake.with(|i| (i.lookups, i.releases, i.sends.len())),
        (0, 0, 0)
    );
}

#[test]
fn a_node_that_is_not_the_vault_node_refuses_requests() {
    let (fake, w, job) = request_rig(true);
    fake.with(|i| i.me = Some(id("home")));
    let e = broker(&fake)
        .request(&origin(&w), &request_args(&job))
        .expect_err("refused");
    assert_eq!(e.code, ErrorCode::Forbidden);
    assert_eq!(fake.with(|i| (i.lookups, i.releases)), (0, 0));
}

#[test]
fn a_malformed_request_is_a_bad_request() {
    let (fake, w, job) = request_rig(true);
    for args in [
        json!({"names": ["api-key"]}),
        json!({"job": job.id}),
        json!({"job": job.id, "names": [1]}),
        json!({"job": "j-missing", "names": ["api-key"]}),
    ] {
        let e = broker(&fake)
            .request(&origin(&w), &args)
            .expect_err("refused");
        assert!(matches!(e.code, ErrorCode::BadRequest | ErrorCode::Failed));
    }
    assert_eq!(fake.with(|i| i.releases), 0);
}

fn attach_value(m: &Member, job: &Job, primary: bool) -> Value {
    json!({
        "job": job,
        "member": m,
        "vaultName": "vault-mac",
        "vaultPrimary": primary,
    })
}

#[test]
fn an_attach_delivers_the_jobs_secrets_and_clears_its_notice() {
    let fake = Arc::new(Fake::default());
    fake.expect("api-key", false);
    let m = worker(&["api-key"]);
    let job = job_on(&m, &["api-key"], JobState::Dispatching);
    live(&fake, &m, &job);
    let out = broker(&fake)
        .attach(&attach_value(&m, &job, true))
        .expect("attached");
    assert_eq!(out["delivered"], json!(["api-key"]));
    assert_eq!(fake.with(|i| i.cleared.clone()), ["j-1"]);
    assert!(fake.with(|i| i.waiting.is_empty()));
}

#[test]
fn an_attach_while_another_node_is_primary_raises_a_notice_and_reads_nothing() {
    let fake = Arc::new(Fake::default());
    fake.expect("api-key", true);
    let m = worker(&["api-key"]);
    let job = job_on(&m, &["api-key"], JobState::Dispatching);
    live(&fake, &m, &job);
    let out = broker(&fake)
        .attach(&attach_value(&m, &job, false))
        .expect("waits");
    assert!(out["waiting"].as_str().is_some());
    assert_eq!(fake.with(|i| i.waiting.clone()), ["j-1"]);
    assert_eq!(
        fake.with(|i| (i.lookups, i.releases, i.sends.len())),
        (0, 0, 0)
    );
}

#[test]
fn an_attach_that_is_refused_fails_and_carries_no_value() {
    let fake = Arc::new(Fake::default());
    fake.expect("api-key", false);
    let m = worker(&[]);
    let job = job_on(&m, &["api-key"], JobState::Dispatching);
    live(&fake, &m, &job);
    let e = broker(&fake)
        .attach(&attach_value(&m, &job, true))
        .expect_err("refused");
    assert_eq!(e.code, ErrorCode::Forbidden);
    assert!(!e.message.contains("NL-MARKER"));
    assert_eq!(fake.with(|i| (i.releases, i.sends.len())), (0, 0));
}

#[test]
fn a_garbled_attach_is_a_bad_request() {
    let fake = Arc::new(Fake::default());
    let e = broker(&fake)
        .attach(&json!({"job": "j-1"}))
        .expect_err("refused");
    assert_eq!(e.code, ErrorCode::BadRequest);
}

#[test]
fn a_revoke_clears_the_notice_and_tells_the_node() {
    let fake = Arc::new(Fake::default());
    let m = worker(&[]);
    let out = broker(&fake).revoke(&json!({"job": "j-1", "node": m.id.as_str()}));
    assert!(out.is_ok());
    assert_eq!(fake.with(|i| i.cleared.clone()), ["j-1"]);
    let sends = fake.with(|i| i.sends.clone());
    assert_eq!(sends.len(), 1);
    assert!(sends[0].0.ends_with(":grant.revoke"));
    let sent: Value = serde_json::from_str(&sends[0].1).unwrap();
    assert!(sent.get("names").is_none(), "{sent}");
    let e = broker(&fake)
        .revoke(&json!({"job": "j-1"}))
        .expect_err("bad");
    assert_eq!(e.code, ErrorCode::BadRequest);
}
