use super::tests::{app, seed, setup, Setup};
use super::*;
use crate::event_assert::results;
use notchling_cluster::grants::decode_env;
use notchling_engine::vault::list::VaultIndex;
use notchling_engine::vault::KeychainError;
use std::sync::atomic::Ordering;

const TOKEN: &str = "fake-token-value-0001";

fn who() -> ReleaseFor {
    ReleaseFor {
        node_name: "worker".to_string(),
        job: "j-1".to_string(),
        command: "make deploy".to_string(),
        folder: "/w/app".to_string(),
        live: false,
        quiet: false,
    }
}

fn names(list: &[&str]) -> Vec<String> {
    list.iter().map(|s| s.to_string()).collect()
}

fn ok() -> Result<(), String> {
    Ok(())
}

fn moved() -> Result<(), String> {
    Err("this machine isn't the primary vault node now".to_string())
}

fn failure(r: Result<Released, ApiError>) -> ApiError {
    match r {
        Err(e) => e,
        Ok(_) => panic!("expected a refusal"),
    }
}

fn pending_release(
    s: &Setup,
    still: fn() -> Result<(), String>,
) -> (std::thread::JoinHandle<Result<Released, ApiError>>, Value) {
    s.room.follows.store(true, Ordering::SeqCst);
    let asked = || {
        let events = s.room.events.lock().unwrap();
        events
            .iter()
            .filter(|e| e.1 == topics::VAULT_APPROVAL_PENDING)
            .count()
    };
    let before = asked();
    let ops = s.ops.clone();
    let user = std::thread::spawn(move || ops.release(&who(), &names(&["gh"]), &still));
    for _ in 0..500 {
        if asked() > before {
            let event = s.room.pending(topics::VAULT_APPROVAL_PENDING).unwrap();
            return (user, event);
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    panic!("no approval asked");
}

fn answer(s: &Setup, event: &Value, decision: &str) {
    let mut args = json!({"id": event["id"], "decision": decision, "digest": event["digest"]});
    if decision == "always" {
        args["for"] = json!("8h");
    }
    s.ops
        .call(&app(), ops::VAULT_APPROVAL_ANSWER, &args)
        .unwrap();
}

#[test]
fn a_release_gives_the_env_and_leaves_the_audit_to_the_caller() {
    let s = setup("rel-plain", true);
    seed(&s, false);
    let got = s.ops.release(&who(), &names(&["GH", "gh"]), &ok).unwrap();
    assert_eq!(got.values.len(), 1);
    assert!(!got.asked);
    let (entry, value) = &got.values[0];
    assert_eq!(entry.id(), "gh");
    let env = decode_env(value).unwrap();
    assert!(env["GH_TOKEN"].expose() == TOKEN, "the value differs");
    assert!(results(&s.sink, "vault.secret_used").is_empty());
    assert!(s.ops.note_released(&who(), "gh", &got));
    assert_eq!(results(&s.sink, "vault.secret_used"), ["given"]);
    assert!(!format!("{:?}", s.sink.events()).contains(TOKEN));
    s.sink.fail_commits(true);
    assert!(!s.ops.note_released(&who(), "gh", &got));
}

#[test]
fn a_lookup_reads_the_list_and_never_a_value() {
    let s = setup("rel-look", true);
    seed(&s, true);
    s.ops.store.forget();
    let reads = *s.item.reads.lock().unwrap();
    let got = s.ops.lookup(&names(&["GH", "reg", "ghost"])).unwrap();
    let said: Vec<(bool, bool)> = got.iter().map(|l| (l.exists, l.asks)).collect();
    assert_eq!(said, [(true, true), (true, false), (false, false)]);
    assert_eq!(*s.item.reads.lock().unwrap(), reads);
}

#[test]
fn while_the_vault_is_off_nothing_is_looked_up_or_released() {
    let s = setup("rel-off", false);
    let e = s.ops.lookup(&names(&["gh"])).unwrap_err();
    let released = failure(s.ops.release(&who(), &names(&["gh"]), &ok));
    assert_eq!(e.code, released.code);
    assert_eq!(*s.item.reads.lock().unwrap(), 0);
}

#[test]
fn a_missing_name_is_named_without_listing_what_is_saved() {
    let s = setup("rel-missing", true);
    seed(&s, false);
    let e = failure(s.ops.release(&who(), &names(&["ghost"]), &ok));
    assert!(e.message.contains("No secret named ghost"), "{}", e.message);
    assert!(!e.message.contains("reg"), "{}", e.message);
}

#[test]
fn ask_first_names_the_node_and_job_and_releases_after_once() {
    let s = setup("rel-once", true);
    seed(&s, true);
    let (user, event) = pending_release(&s, ok);
    assert_eq!(event["names"], json!(["gh"]));
    assert_eq!(event["command"], "make deploy");
    assert_eq!(event["folder"], "/w/app");
    assert_eq!(event["verified"], json!({"node": "worker", "job": "j-1"}));
    assert!(!format!("{event}").contains(TOKEN));
    answer(&s, &event, "once");
    let got = user.join().unwrap().unwrap();
    assert!(got.asked);
    assert_eq!(got.values.len(), 1);
    assert_eq!(s.ops.store.entry("gh").unwrap().unwrap().ask, Some(true));
}

#[test]
fn a_denied_release_gives_nothing_and_is_audited_as_denied() {
    let s = setup("rel-deny", true);
    seed(&s, true);
    let (user, event) = pending_release(&s, ok);
    answer(&s, &event, "deny");
    let e = failure(user.join().unwrap());
    assert_eq!(
        (e.code, e.message.as_str()),
        (ErrorCode::NeedsApproval, "The user didn't allow it.")
    );
    assert!(crate::vault_ops::was_denied(&e));
    assert_eq!(results(&s.sink, "vault.secret_used"), ["denied"]);
    assert!(!format!("{:?}", s.sink.events()).contains(TOKEN));
}

#[test]
fn always_allow_stops_asking_for_that_secret() {
    let s = setup("rel-always", true);
    seed(&s, true);
    let (user, event) = pending_release(&s, ok);
    answer(&s, &event, "always");
    let got = user.join().unwrap().unwrap();
    assert!(s.ops.note_released(&who(), "gh", &got));
    assert!(s
        .ops
        .store
        .entry("gh")
        .unwrap()
        .unwrap()
        .allowed_at(super::release::now_secs()));
    let again = s.ops.release(&who(), &names(&["gh"]), &ok).unwrap();
    assert!(!again.asked);
}

fn release_as(
    s: &Setup,
    live: bool,
) -> (std::thread::JoinHandle<Result<Released, ApiError>>, Value) {
    s.room.follows.store(true, Ordering::SeqCst);
    let before = s.room.events.lock().unwrap().len();
    let ops = s.ops.clone();
    let user = std::thread::spawn(move || {
        let who = ReleaseFor { live, ..who() };
        ops.release(&who, &names(&["gh"]), &ok)
    });
    for _ in 0..500 {
        let events = s.room.events.lock().unwrap();
        let asked = events[before..]
            .iter()
            .any(|e| e.1 == topics::VAULT_APPROVAL_PENDING);
        drop(events);
        if asked || user.is_finished() {
            break;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    let event = s.room.pending(topics::VAULT_APPROVAL_PENDING).unwrap();
    (user, event)
}

fn digest_without_and_with_live(event: &Value) -> (String, String) {
    let mut bound = json!({});
    for field in [
        "id",
        "names",
        "revisions",
        "fields",
        "command",
        "folder",
        "verified",
    ] {
        bound[field] = event[field].clone();
    }
    let plain = super::asks::digest_of(&bound);
    bound["live"] = json!(true);
    (plain, super::asks::digest_of(&bound))
}

#[test]
fn a_quiet_release_shows_no_card_and_writes_no_log_line() {
    let s = setup("rel-quiet", true);
    seed(&s, true);
    s.room.follows.store(true, Ordering::SeqCst);
    let logged = format!("{:?}", s.sink.events());
    let ops = s.ops.clone();
    let user = std::thread::spawn(move || {
        let who = ReleaseFor {
            live: true,
            quiet: true,
            ..who()
        };
        [
            ops.release(&who, &names(&["gh"]), &ok).map(|_| ()),
            ops.release_key(&who, "gh", &ok).map(|_| ()),
        ]
    });
    for _ in 0..1000 {
        if user.is_finished() {
            break;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(user.is_finished(), "a card is waiting");
    for tried in user.join().unwrap() {
        let refused = tried.expect_err("nothing is released");
        assert_eq!(reason_of(&refused), Some(WOULD_ASK));
    }
    assert!(s.room.pending(topics::VAULT_APPROVAL_PENDING).is_none());
    assert_eq!(format!("{:?}", s.sink.events()), logged);
}

#[test]
fn a_live_run_says_so_in_the_event_the_digest_the_pending_list_and_the_log() {
    let s = setup("rel-live-said", true);
    seed(&s, true);
    let (user, event) = release_as(&s, true);
    assert_eq!(event["live"], true);
    let (plain, live) = digest_without_and_with_live(&event);
    assert_eq!(event["digest"], live);
    assert_ne!(event["digest"], plain);
    let listed = s.ops.call(&app(), ops::VAULT_PENDING, &json!({})).unwrap();
    assert!(listed.to_string().contains("\"live\":true"), "{listed}");
    answer(&s, &event, "once");
    let got = user.join().unwrap().unwrap();
    let who = ReleaseFor {
        live: true,
        ..who()
    };
    assert!(s.ops.note_released(&who, "gh", &got));
    assert!(format!("{:?}", s.sink.events()).contains("live"));

    let (user, event) = release_as(&s, false);
    assert!(event.get("live").is_none());
    assert_eq!(event["digest"], digest_without_and_with_live(&event).0);
    answer(&s, &event, "deny");
    assert!(user.join().unwrap().is_err());
}

#[test]
fn always_for_a_normal_run_and_for_a_live_run_are_two_different_yeses() {
    for first in [false, true] {
        let s = setup("rel-live-always", true);
        seed(&s, true);
        let (user, event) = release_as(&s, first);
        answer(&s, &event, "always");
        let got = user.join().unwrap().unwrap();
        let same = ReleaseFor {
            live: first,
            ..who()
        };
        assert!(s.ops.note_released(&same, "gh", &got));
        assert!(!s.ops.release(&same, &names(&["gh"]), &ok).unwrap().asked);

        let (user, event) = release_as(&s, !first);
        assert!(!user.is_finished(), "the other kind of run wasn't asked");
        assert_eq!(event.get("live").is_some(), !first);
        answer(&s, &event, "deny");
        assert!(user.join().unwrap().is_err());
    }
}

#[test]
fn an_approval_that_comes_too_late_reads_no_value_and_stops_asking_for_nothing_more() {
    let s = setup("rel-moved", true);
    seed(&s, true);
    s.ops.store.forget();
    let reads = *s.item.reads.lock().unwrap();
    let (user, event) = pending_release(&s, moved);
    answer(&s, &event, "once");
    let e = failure(user.join().unwrap());
    assert_eq!(e.code, ErrorCode::Forbidden);
    assert_eq!(*s.item.reads.lock().unwrap(), reads);
    assert_eq!(results(&s.sink, "vault.secret_used"), ["cancelled"]);
    assert!(!format!("{:?}", s.sink.events()).contains(TOKEN));
}

#[test]
fn ask_first_with_no_app_reads_no_value() {
    let s = setup("rel-noapp", true);
    seed(&s, true);
    s.ops.store.forget();
    let reads = *s.item.reads.lock().unwrap();
    let e = failure(s.ops.release(&who(), &names(&["gh"]), &ok));
    assert_eq!(e.code, ErrorCode::NeedsApproval);
    assert!(!crate::vault_ops::was_denied(&e));
    assert_eq!(*s.item.reads.lock().unwrap(), reads);
    assert_eq!(results(&s.sink, "vault.secret_used"), ["no_app"]);
}

#[test]
fn a_host_key_is_released_without_a_card_even_for_an_ask_first_entry_and_audited() {
    let s = setup("rel-host", true);
    seed(&s, true);
    let key = s
        .ops
        .release_host_key("GH", "/w/app", "notchling agent host")
        .unwrap();
    assert_eq!(key.as_str(), TOKEN);
    assert!(s.room.pending(topics::VAULT_APPROVAL_PENDING).is_none());
    assert!(results(&s.sink, "vault.secret_used").is_empty());
    assert!(s
        .ops
        .note_host_key("GH", "/w/app", "notchling agent host", true));
    assert_eq!(results(&s.sink, "vault.secret_used"), ["given"]);
    assert!(!format!("{:?}", s.sink.events()).contains(TOKEN));
}

#[test]
fn a_host_key_is_refused_while_the_vault_is_off_or_the_name_is_missing() {
    let off = setup("rel-host-off", false);
    assert!(off.ops.release_host_key("gh", "/w/app", "host").is_err());
    assert_eq!(*off.item.reads.lock().unwrap(), 0);
    assert!(results(&off.sink, "vault.secret_used").is_empty());
    let on = setup("rel-host-missing", true);
    seed(&on, false);
    let e = on
        .ops
        .release_host_key("nope", "/w/app", "host")
        .unwrap_err();
    assert!(e.message.contains("No secret named nope"), "{}", e.message);
    assert!(results(&on.sink, "vault.secret_used").is_empty());
}

fn hosts_over(
    s: &Setup,
    spawner: Arc<notchling_engine::tools::acp::fake::FakeSpawner>,
) -> (Arc<crate::agent_runner::AgentHosts>, std::path::PathBuf) {
    use notchling_agent::endpoints::{Registry, Saved, FILE};
    let file = s.dir.join(FILE);
    let mut registry = Registry::default();
    let mut row = Saved::new("gpu", "custom", "https://gpu.example/v1");
    row.entry = Some("GH".to_string());
    registry.upsert(row);
    registry.save(&file).unwrap();
    let hosts = crate::agent_runner::AgentHosts::new(
        Arc::new(crate::acting::Acting::in_memory(true)),
        Arc::new(crate::acting_ops_tests::FakeRoom::default()),
        spawner,
        Arc::new(crate::agent_runner::VaultKeys {
            vault: s.ops.clone(),
            endpoints: file.clone(),
        }),
        crate::agent_runner::HostSetup {
            home: s.dir.join("agent"),
            trash: s.dir.join("trash"),
            binary: Some("/fake/notchling".into()),
            timing: notchling_engine::tools::notchling_agent::Timing::default(),
        },
    );
    (hosts, file)
}

fn gpu() -> crate::agent_launch::Pick {
    crate::agent_launch::Pick {
        endpoint: "gpu".into(),
        model: "m".into(),
        mode: "ask".into(),
        network: None,
    }
}

#[test]
fn a_host_key_is_audited_as_given_once_before_the_host_is_spawned() {
    use notchling_engine::tools::acp::fake::FakeSpawner;
    let s = setup("rel-host-spawn-ok", true);
    seed(&s, true);
    let spawner = Arc::new(FakeSpawner::with_responder(
        crate::agent_runner::tests::responder(),
    ));
    let (hosts, _) = hosts_over(&s, spawner.clone());
    hosts.start("/w/app", &gpu()).unwrap();
    assert_eq!(results(&s.sink, "vault.secret_used"), ["given"]);
    assert_eq!(spawner.calls().len(), 1);
    crate::agent_runner::tests::shut(&hosts, &spawner);
}

#[test]
fn a_host_key_whose_host_fails_to_start_is_audited_as_given_then_failed() {
    use notchling_engine::tools::acp::fake::FakeSpawner;
    let s = setup("rel-host-spawn-fail", true);
    seed(&s, true);
    let spawner = Arc::new(FakeSpawner::new());
    spawner.refuse_with("no such binary");
    let (hosts, _) = hosts_over(&s, spawner);
    let e = hosts.start("/w/app", &gpu()).unwrap_err();
    assert!(e.message.contains("no such binary"), "{}", e.message);
    assert_eq!(results(&s.sink, "vault.secret_used"), ["given", "failed"]);
    assert!(!format!("{:?}", s.sink.events()).contains(TOKEN));
}

struct LockedItem;

impl VaultKeychain for LockedItem {
    fn read(&self) -> Result<Option<Vec<u8>>, KeychainError> {
        Err(KeychainError::Denied)
    }

    fn write(&self, _: &[u8]) -> Result<(), KeychainError> {
        Err(KeychainError::Denied)
    }
}

fn seen(ops: &VaultOps) -> (Option<bool>, bool) {
    let found = ops.lookup(&names(&["gh"])).ok();
    (found.map(|looked| looked[0].exists), ops.holds_any())
}

#[test]
fn a_vault_that_is_off_or_unreadable_says_nothing_is_missing() {
    let s = setup("rel-seen-off", true);
    seed(&s, false);
    assert_eq!(seen(&s.ops), (Some(true), true));
    s.switch.set(false);
    assert_eq!(seen(&s.ops), (None, false));
    s.switch.set(true);
    let name = notchling_engine::vault::list::INDEX_DOC;
    notchling_engine::store::put_doc(&s.dir, name, "not the list").unwrap();
    assert_eq!(seen(&s.ops), (None, false));
}

#[test]
fn a_locked_vault_still_names_what_it_holds() {
    let s = setup("rel-seen-locked", true);
    seed(&s, false);
    let store = VaultStore::new(VaultIndex::in_data(&s.dir), Box::new(LockedItem));
    let locked = VaultOps::new(s.switch.clone(), store, s.room.clone());
    assert_eq!(seen(&locked), (Some(true), true));
}

#[test]
fn an_empty_vault_as_on_a_machine_just_made_primary_holds_nothing() {
    let s = setup("rel-seen-empty", true);
    assert_eq!(seen(&s.ops), (Some(false), false));
}
