use super::*;
use crate::bots_build_ports::{BuildItem, PublishAction, PublishRequest};
use notchling_work::bots::machine::{Detail, State};
use notchling_work::bots::publish_ledger::Query;
use notchling_work::github::write::WriteTransport;
use notchling_work::github::write_fake::{FakeWrite, FAKE_JWT, FAKE_TOKEN};
use std::sync::atomic::{AtomicU32, Ordering};

struct FakeKeys(AtomicU32);

impl Keys for FakeKeys {
    fn check_upload(&self, _: &[&[u8]]) -> Result<(), Failure> {
        Ok(())
    }

    fn jwt(&self, _: &str, _: &str, _: &str, _: &str) -> Result<Zeroizing<String>, Failure> {
        self.0.fetch_add(1, Ordering::SeqCst);
        Ok(Zeroizing::new(FAKE_JWT.to_string()))
    }
}

struct Rig {
    publish: RealPublish,
    write: Arc<FakeWrite>,
    keys: Arc<FakeKeys>,
    store: Arc<BotStore>,
    bots: Arc<SwitchFlag>,
    vault: Arc<SwitchFlag>,
}

fn rig() -> Rig {
    let write = Arc::new(FakeWrite::new("owner/name"));
    let transport: Arc<dyn WriteTransport> = write.clone();
    let keys = Arc::new(FakeKeys(AtomicU32::new(0)));
    let store = Arc::new(BotStore::in_memory_for_tests());
    let bots = SwitchFlag::in_memory("bots", "Bots are off.", true);
    let vault = SwitchFlag::in_memory("vault", "The vault is off.", true);
    let publish = RealPublish::new(
        store.clone(),
        AppClient::new(transport),
        keys.clone(),
        [bots.clone(), vault.clone()],
        std::env::temp_dir(),
        Arc::new(|| 1_800_000_000_000),
    );
    Rig {
        publish,
        write,
        keys,
        store,
        bots,
        vault,
    }
}

fn request(action: PublishAction, ordinal: Option<u32>) -> PublishRequest {
    PublishRequest {
        item: BuildItem {
            organization: "o".into(),
            project: "p".into(),
            item: "w1".into(),
            run: None,
        },
        repo: "owner/name".into(),
        state: State::Building,
        attempt: 1,
        step: Detail::Writing,
        ordinal,
        action,
    }
}

#[test]
fn an_issue_is_filed_once_and_the_key_is_used_once_per_token() {
    let r = rig();
    let first = r
        .publish
        .publish(request(
            PublishAction::Issue {
                title: "t".into(),
                body: "b".into(),
            },
            None,
        ))
        .expect("filed");
    let again = r
        .publish
        .publish(request(
            PublishAction::Issue {
                title: "t".into(),
                body: "b".into(),
            },
            None,
        ))
        .expect("same");
    assert_eq!(first, again);
    assert_eq!(r.write.issues().len(), 1);
    r.publish
        .publish(request(
            PublishAction::Comment {
                number: first.number.unwrap_or(0),
                body: "s".into(),
            },
            Some(1),
        ))
        .expect("comment");
    assert_eq!(r.keys.0.load(Ordering::SeqCst), 1);
    assert_eq!(r.write.mints(), 1);
}

#[test]
fn with_the_vault_off_it_refuses_with_vault_off_and_acts_on_nothing() {
    let r = rig();
    r.vault.set(false);
    let error = r
        .publish
        .publish(request(
            PublishAction::Issue {
                title: "t".into(),
                body: "b".into(),
            },
            None,
        ))
        .expect_err("refused");
    assert_eq!(error.reason, "vault_off");
    assert!(r.write.calls().is_empty());
    assert_eq!(r.keys.0.load(Ordering::SeqCst), 0);
    r.vault.set(true);
    r.bots.set(false);
    let error = r
        .publish
        .publish(request(
            PublishAction::Issue {
                title: "t".into(),
                body: "b".into(),
            },
            None,
        ))
        .expect_err("refused");
    assert_eq!(error.reason, "switch_off");
    assert!(r.write.calls().is_empty());
}

#[test]
fn push_checks_the_switches_before_reading_the_clone_or_github() {
    let r = rig();
    let push = || {
        request(
            PublishAction::Push {
                branch: "agent/7-fix".into(),
                clone: PathBuf::new(),
                sha: "a".repeat(40),
            },
            None,
        )
    };
    r.bots.set(false);
    assert_eq!(r.publish.publish(push()).unwrap_err().reason, "switch_off");
    r.bots.set(true);
    r.vault.set(false);
    assert_eq!(r.publish.publish(push()).unwrap_err().reason, "vault_off");
    assert!(r.write.calls().is_empty());
}

#[test]
fn ready_needs_the_recorded_draft_and_a_push_needs_a_branch() {
    let r = rig();
    let error = r
        .publish
        .publish(request(PublishAction::Ready { number: 5 }, None))
        .expect_err("no draft");
    assert_eq!(error.reason, "no_draft_pr");
    let error = r
        .publish
        .publish(request(
            PublishAction::Comment {
                number: 0,
                body: "x".into(),
            },
            None,
        ))
        .expect_err("bad");
    assert_eq!(error.reason, "bad_publish_target");
    assert!(r.write.acts().is_empty());
}

#[test]
fn the_ledger_and_the_fake_hold_no_token() {
    let r = rig();
    r.publish
        .publish(request(
            PublishAction::Label {
                number: 5,
                label: "notchling:ready".into(),
            },
            None,
        ))
        .expect("label");
    r.publish
        .publish(request(
            PublishAction::Unlabel {
                number: 5,
                label: "notchling:ready".into(),
            },
            Some(1),
        ))
        .expect("unlabel");
    assert!(r.write.labels(5).is_empty());
    let rows = r
        .store
        .publishes(Query {
            organization: None,
            item: None,
            project: None,
            limit: 20,
            before: None,
        })
        .expect("rows");
    assert_eq!(rows.len(), 2);
    let text = format!("{rows:?}");
    assert!(!text.contains(FAKE_TOKEN) && !text.contains(FAKE_JWT));
}

#[test]
fn key_failures_map_to_plain_reasons() {
    use notchling_local_api::{ApiError, ErrorCode};
    let off = ApiError::new(ErrorCode::Forbidden, "off").with_reason("switch_off");
    assert_eq!(key_failure(&off), Failure::Refused("vault_off"));
    let gone = ApiError::new(ErrorCode::Forbidden, "x").with_reason("expired");
    assert_eq!(key_failure(&gone), Failure::Refused("key_not_released"));
    let busy = ApiError::new(ErrorCode::Forbidden, "x").with_reason("busy");
    assert_eq!(key_failure(&busy), Failure::Refused("key_not_released"));
    let other = ApiError::new(ErrorCode::Internal, "x");
    assert_eq!(key_failure(&other), Failure::Failed("key_unavailable"));
}

#[test]
fn one_build_publishes_at_a_time_and_a_crash_does_not_block_the_next() {
    let busy = Arc::new(Mutex::new(()));
    let held = one_at_a_time(&busy).expect("free");
    let refused = one_at_a_time(&busy).expect_err("held");
    assert_eq!(refused.reason, "publisher_busy");
    drop(held);
    let inner = busy.clone();
    let crashed = std::thread::spawn(move || {
        let _one = inner.lock().expect("free");
        panic!("crash while publishing");
    });
    assert!(crashed.join().is_err());
    assert!(one_at_a_time(&busy).is_ok());
}
