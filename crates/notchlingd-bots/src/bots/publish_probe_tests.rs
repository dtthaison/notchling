use super::*;
use crate::bots_publish::{Keys, RealPublish};
use notchling_work::bots::publish::Failure;
use notchling_work::github::write::{AppClient, WriteTransport};
use notchling_work::github::write_fake::{FakeWrite, FAKE_JWT, FAKE_TOKEN};
use std::sync::Mutex;
use zeroize::Zeroizing;

const BASE: &str = "1111111111111111111111111111111111111111";
const HEAD: &str = "2222222222222222222222222222222222222222";

pub(crate) struct FakeKeys;

impl Keys for FakeKeys {
    fn check_upload(&self, _: &[&[u8]]) -> Result<(), Failure> {
        Ok(())
    }

    fn jwt(&self, _: &str, _: &str, _: &str, _: &str) -> Result<Zeroizing<String>, Failure> {
        Ok(Zeroizing::new(FAKE_JWT.to_string()))
    }
}

pub(crate) struct Port {
    inner: RealPublish,
    pushes: Mutex<Vec<(String, u64)>>,
}

impl Publish for Port {
    fn publish(&self, request: PublishRequest) -> Result<PublishResult, BuildFailure> {
        self.inner.publish(request)
    }
}

impl ProbePort for Port {
    fn probe_push(
        &self,
        _: &BuildItem,
        repo: &str,
        issue: u64,
        _: u32,
    ) -> Result<ProbePush, BuildFailure> {
        self.pushes
            .lock()
            .expect("pushes")
            .push((repo.into(), issue));
        Ok(ProbePush {
            branch: format!("agent/{issue}-probe"),
            base: BASE.into(),
            sha: HEAD.into(),
        })
    }
}

struct One(Result<Target, &'static str>);

impl Targets for One {
    fn pick(&self, _: Option<&str>) -> Result<Target, &'static str> {
        self.0.clone()
    }
}

pub(crate) struct Rig {
    pub probe: PublishProbe,
    pub write: Arc<FakeWrite>,
    pub store: Arc<BotStore>,
    pub switch: Arc<SwitchFlag>,
    pub port: Arc<Port>,
}

pub(crate) fn target() -> Target {
    Target {
        organization: "o".into(),
        project: "p".into(),
        repo: "owner/name".into(),
    }
}

pub(crate) fn rig(target: Result<Target, &'static str>) -> Rig {
    let write = Arc::new(FakeWrite::new("owner/name"));
    write.add_issue(9, "a test issue", "someone");
    let transport: Arc<dyn WriteTransport> = write.clone();
    let store = Arc::new(BotStore::in_memory_for_tests());
    let bots = SwitchFlag::in_memory("bots", "Bots are off.", true);
    let vault = SwitchFlag::in_memory("vault", "The vault is off.", true);
    let port = Arc::new(Port {
        inner: RealPublish::new(
            store.clone(),
            AppClient::new(transport),
            Arc::new(FakeKeys),
            [bots.clone(), vault],
            std::env::temp_dir(),
            Arc::new(|| 1_800_000_000_000),
        ),
        pushes: Mutex::new(Vec::new()),
    });
    Rig {
        probe: PublishProbe::new(port.clone(), Arc::new(One(target)), bots.clone()),
        write,
        store,
        switch: bots,
        port,
    }
}

#[test]
fn a_dry_run_lists_the_actions_and_acts_on_nothing() {
    let r = rig(Ok(target()));
    let out = r.probe.call(&json!({"issue": 9})).expect("dry");
    assert_eq!(out["live"], false);
    assert_eq!(out["acted"], false);
    assert_eq!(out["repo"], "owner/name");
    assert_eq!(out["actions"], json!(ACTIONS));
    assert!(r.write.calls().is_empty());
    assert!(r.port.pushes.lock().expect("pushes").is_empty());
    let none = rig(Err("no_project"));
    let out = none
        .probe
        .call(&json!({"issue": 9, "live": false}))
        .expect("dry");
    assert_eq!(out["repo"], Value::Null);
}

#[test]
fn a_live_run_does_every_action_once_and_a_second_run_does_nothing_more() {
    let r = rig(Ok(target()));
    let first = r
        .probe
        .call(&json!({"issue": 9, "live": true}))
        .expect("live");
    assert_eq!(first["ok"], true, "{first}");
    let names: Vec<&str> = first["results"]
        .as_array()
        .expect("results")
        .iter()
        .map(|v| v["action"].as_str().expect("name"))
        .collect();
    assert_eq!(names, ACTIONS);
    assert_eq!(r.write.pulls().len(), 1);
    assert_eq!(r.write.comments().len(), 1);
    assert!(r.write.comments()[0]["body"]
        .as_str()
        .expect("body")
        .starts_with(word("bots-publish-probe-updated")));
    assert_eq!(r.write.issues().len(), 2);
    let acts = r.write.acts().len();
    let second = r
        .probe
        .call(&json!({"issue": 9, "live": true}))
        .expect("again");
    assert_eq!(second["ok"], true, "{second}");
    assert_eq!(r.write.acts().len(), acts);
    assert_eq!(r.write.pulls().len(), 1);
    assert_eq!(r.write.issues().len(), 2);
    let rows = r
        .store
        .publishes(notchling_work::bots::publish_ledger::Query {
            organization: Some("o"),
            item: Some("probe-9"),
            project: None,
            limit: 50,
            before: None,
        })
        .expect("rows");
    assert_eq!(rows.len(), ACTIONS.len() - 1);
    assert!(rows.iter().all(|row| row.state == "done"));
}

#[test]
fn the_probe_publishes_localized_titles_bodies_and_comments() {
    use notchling_work::bots::publish_text::word;

    let r = rig(Ok(target()));
    r.write.fail_next("PATCH", "/issues/comments/", 500);
    let first = r.probe.call(&json!({"issue": 9, "live": true})).unwrap();
    assert_eq!(first["ok"], false);
    assert!(r.write.comments()[0]["body"]
        .as_str()
        .unwrap()
        .starts_with(word("bots-publish-probe-comment")));

    let second = r.probe.call(&json!({"issue": 9, "live": true})).unwrap();
    assert_eq!(second["ok"], true, "{second}");
    assert!(r.write.comments()[0]["body"]
        .as_str()
        .unwrap()
        .starts_with(word("bots-publish-probe-updated")));
    let issues = r.write.issues();
    let child = issues.iter().find(|row| row["number"] != 9).unwrap();
    let title = word("bots-publish-probe-title");
    assert_eq!(child["title"], title);
    assert!(child["body"]
        .as_str()
        .unwrap()
        .starts_with(word("bots-publish-probe-file")));
    assert_eq!(r.write.pulls()[0]["title"], title);
}

#[test]
fn a_failed_step_stops_the_run_and_names_the_reason() {
    let r = rig(Ok(target()));
    r.write.fail_next("POST", "/comments", 403);
    let out = r
        .probe
        .call(&json!({"issue": 9, "live": true}))
        .expect("reply");
    assert_eq!(out["ok"], false);
    let results = out["results"].as_array().expect("results");
    assert_eq!(results.len(), 3);
    assert_eq!(results[2]["ok"], false);
    assert_eq!(results[2]["reason"], "github_forbidden");
    assert!(r.port.pushes.lock().expect("pushes").is_empty());
}

#[test]
fn the_probe_needs_the_bots_switch_a_real_issue_number_and_one_project() {
    let r = rig(Ok(target()));
    for args in [
        json!({}),
        json!({"issue": 0}),
        json!({"issue": "9"}),
        json!({"issue": 9, "live": "yes"}),
    ] {
        assert!(r.probe.call(&args).is_err(), "{args}");
    }
    r.switch.set(false);
    let error = r.probe.call(&json!({"issue": 9})).expect_err("off");
    assert_eq!(error.data.expect("data")["reason"], "switch_off");
    assert!(r.write.calls().is_empty());
    for reason in ["no_project", "which_project"] {
        let r = rig(Err(reason));
        let error = r
            .probe
            .call(&json!({"issue": 9, "live": true}))
            .expect_err("no target");
        assert_eq!(error.data.expect("data")["reason"], reason);
        assert!(r.write.calls().is_empty());
    }
}

#[test]
fn nothing_the_probe_returns_holds_a_token() {
    let r = rig(Ok(target()));
    let out = r
        .probe
        .call(&json!({"issue": 9, "live": true}))
        .expect("live");
    let text = out.to_string();
    for secret in [FAKE_TOKEN, FAKE_JWT] {
        assert!(!text.contains(secret));
    }
    assert!(r.write.seen_anywhere("probe-9"));
}
