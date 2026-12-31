use super::tests_support::*;
use super::*;
use crate::lanes::service_for;
use serde_json::Value;

fn big_oauth(n: u8, v: u8) -> Value {
    let mut o = oauth(n, v, LATER);
    let filler: String = "FAKE-scope-".chars().cycle().take(5_000).collect();
    o["scopes"] = json!([filler]);
    o
}

#[test]
fn a_live_login_no_account_can_be_found_for_is_never_overwritten() {
    let w = World::new("safe-anon");
    let item = json!({"claudeAiOauth": oauth(1, 1, NOW - 1)}).to_string();
    w.chain.put(LIVE_SERVICE, "me", &item);
    w.tmp.write("home/.claude.json", "{}");
    w.saved(2, 1, LATER);

    let e = w.store.switch_to(&id(2)).unwrap_err();

    assert!(e.0.contains("couldn't be saved"), "{e}");
    assert_eq!(
        w.chain.get(LIVE_SERVICE, "me").as_deref(),
        Some(item.as_str())
    );
    assert_eq!(w.config_text(), "{}");
}

#[derive(Default)]
pub(super) struct Stuck {
    call: std::sync::Mutex<Option<(&'static str, String)>>,
}

impl Stuck {
    pub(super) fn set(&self, call: Option<(&'static str, String)>) {
        *self.call.lock().unwrap() = call;
    }
}

struct StuckRunner {
    chain: Arc<crate::accounts::fake::MemoryKeychain>,
    stuck: Arc<Stuck>,
}

impl crate::accounts::keychain::SecurityRunner for StuckRunner {
    fn run(
        &self,
        args: &[String],
        stdin: Option<&[u8]>,
    ) -> Result<crate::accounts::keychain::SecurityOutput, crate::accounts::keychain::KeychainError>
    {
        let stuck = self.stuck.call.lock().unwrap().clone();
        if stuck.is_some_and(|(verb, account)| {
            args.first().is_some_and(|a| a == verb) && args.contains(&account)
        }) {
            return Err(crate::accounts::keychain::KeychainError::Run(
                "refused".into(),
            ));
        }
        self.chain.run(args, stdin)
    }
}

pub(super) fn stuck_world(tag: &str) -> (World, Arc<Stuck>) {
    let stuck = Arc::new(Stuck::default());
    let held = stuck.clone();
    let w = World::over(tag, |chain| Arc::new(StuckRunner { chain, stuck: held }));
    (w, stuck)
}

#[test]
fn a_removal_that_kept_one_part_of_the_login_in_use_stops_no_sync_or_switch() {
    for (stuck_part, then_switch) in [0, 2, 4].into_iter().flat_map(|p| [(p, false), (p, true)]) {
        let (w, stuck) = stuck_world(&format!("safe-stuck-{stuck_part}-{then_switch}"));
        w.signed_in(1, 1);
        let item = json!({"claudeAiOauth": big_oauth(1, 1)}).to_string();
        w.chain.put(LIVE_SERVICE, "me", &item);
        w.answers_profile(1);
        w.saved(2, 1, LATER);
        w.store.sync().unwrap();
        let part = format!("{}#{stuck_part}", id(1));
        assert!(w.chain.get(SAVED_SERVICE, &part).is_some(), "{stuck_part}");

        stuck.set(Some(("delete-generic-password", part)));
        assert!(w.store.remove(&id(1)).is_err());
        stuck.set(None);

        if then_switch {
            w.store.switch_to(&id(2)).unwrap();
            assert_eq!(w.live_item()["claudeAiOauth"], oauth(2, 1, LATER));
        } else {
            w.store.sync().unwrap();
        }
        let saved = w
            .store
            .saved_login(&id(1))
            .unwrap()
            .and_then(|s| s.object("claudeAiOauth"))
            .map(Login::into_value);
        assert_eq!(saved, Some(big_oauth(1, 1)), "{stuck_part} {then_switch}");
        w.store.remove(&id(1)).unwrap();
        assert!(w.chain.names().iter().all(|(_, a)| !a.starts_with(&id(1))));
    }
}

#[test]
fn a_damaged_copy_of_a_known_login_is_rebuilt_from_its_profile_when_the_config_does_not_name_it() {
    let another = json!({"oauthAccount": oauth_account(2)}).to_string();
    for (tag, config) in [("none", "{}".to_string()), ("another", another)] {
        let (w, stuck) = stuck_world(&format!("safe-unnamed-{tag}"));
        w.signed_in(1, 1);
        let item = json!({"claudeAiOauth": big_oauth(1, 1)}).to_string();
        w.chain.put(LIVE_SERVICE, "me", &item);
        w.answers_profile(1);
        w.saved(2, 1, LATER);
        w.store.sync().unwrap();
        stuck.set(Some(("delete-generic-password", format!("{}#2", id(1)))));
        assert!(w.store.remove(&id(1)).is_err());
        stuck.set(None);
        w.tmp.write("home/.claude.json", &config);
        assert!(w.store.saved_login(&id(1)).is_err(), "{tag}");

        w.store.sync().unwrap();
        assert!(w.store.saved_login(&id(1)).is_err(), "{tag}");

        w.answers_profile(1);
        w.store.switch_to(&id(2)).unwrap();
        let saved = w.store.saved_login(&id(1)).unwrap().unwrap().into_value();
        assert_eq!(saved["claudeAiOauth"], big_oauth(1, 1), "{tag}");
        assert_eq!(saved["oauthAccount"]["emailAddress"], email(1), "{tag}");
        assert_eq!(w.token_requests(), 0, "{tag}");
    }
}

#[test]
fn a_saved_login_the_keychain_cannot_read_still_stops_the_sync() {
    let (w, stuck) = stuck_world("safe-unread");
    w.signed_in(1, 1);
    w.answers_profile(1);
    w.store.sync().unwrap();
    let kept = w.chain.get(SAVED_SERVICE, &id(1));
    assert!(kept.is_some());

    w.signed_in(1, 2);
    stuck.set(Some(("find-generic-password", id(1))));
    assert!(w.store.sync().is_err());
    assert_eq!(w.chain.get(SAVED_SERVICE, &id(1)), kept);
}

#[test]
fn a_long_live_login_is_saved_in_parts_and_switching_back_to_it_is_refused_cleanly() {
    let w = World::new("safe-long");
    w.signed_in(1, 1);
    let item = json!({"claudeAiOauth": big_oauth(1, 1)}).to_string();
    w.chain.put(LIVE_SERVICE, "me", &item);
    w.answers_profile(1);
    w.saved(2, 1, LATER);

    w.store.switch_to(&id(2)).unwrap();

    let saved = w
        .store
        .saved_login(&id(1))
        .unwrap()
        .and_then(|s| s.object("claudeAiOauth"))
        .map(Login::into_value);
    assert_eq!(
        saved,
        Some(big_oauth(1, 1)),
        "the long login was kept whole"
    );
    assert!(w
        .chain
        .get(SAVED_SERVICE, &format!("{}#0", id(1)))
        .is_some());
    let (live, config) = (w.chain.get(LIVE_SERVICE, "me"), w.config_text());
    let e = w.store.switch_to(&id(1)).unwrap_err();
    assert!(e.0.contains("too long"), "{e}");
    assert_eq!(w.chain.get(LIVE_SERVICE, "me"), live);
    assert_eq!(w.config_text(), config);
}

fn lane_world(tag: &str) -> (World, crate::lanes::Lane, String) {
    let w = World::new(tag);
    w.signed_in(1, 1);
    w.answers_profile(1);
    w.saved(2, 1, LATER);
    w.saved(3, 1, LATER);
    w.tmp.write("home/.claude/settings.json", "{}");
    let lane = w.store.open_lane(&id(2)).unwrap();
    let service = service_for(&lane.path).unwrap();
    (w, lane, service)
}

#[test]
fn a_half_removed_spare_asks_for_a_sign_in_and_leaves_the_lane_swap_to_another_account() {
    for read_first in [true, false] {
        let (w, _, _) = lane_world(&format!("safe-lane-damaged-{read_first}"));
        w.saved(4, 1, LATER);
        w.chain.put(LIVE_SERVICE, "me", "{}");
        let damaged = format!("{}gone", crate::accounts::chunked::HEADER);
        w.chain.put(SAVED_SERVICE, &id(3), &damaged);

        if read_first {
            let _ = w.store.usage_token(&id(3));
        } else {
            let first = w.store.switch_swapping(&id(2), None, &SwitchWhy::USER);
            assert!(first.is_err());
        }
        let moved = w.store.switch_swapping(&id(2), None, &SwitchWhy::USER);

        let moved = moved.unwrap_or_else(|e| panic!("{read_first}: {e}"));
        assert_ne!(moved.lane_move.map(|m| m.to), Some(id(3)), "{read_first}");
        let spare = moved.snapshot.accounts.iter().find(|a| a.id == id(3));
        assert!(spare.is_some_and(|a| a.needs_login), "{read_first}");
        assert!(
            w.store.usage_token(&id(3)).unwrap().is_none(),
            "{read_first}"
        );
    }
}

#[test]
fn a_lane_login_that_is_another_accounts_is_never_removed_or_replaced() {
    let (w, lane, service) = lane_world("safe-lane-other");
    let other = json!({"claudeAiOauth": oauth(2, 2, LATER)}).to_string();
    w.chain.put(&service, "me", &other);
    w.answers_profile(3);

    let e = w.store.close_lane(&lane.name).unwrap_err();
    assert!(e.0.contains("couldn't be saved"), "{e}");
    assert_eq!(w.chain.get(&service, "me").as_deref(), Some(other.as_str()));
    assert_eq!(w.store.lanes().len(), 1);

    w.answers_profile(3);
    let e = w.store.switch_lane(&lane.name, &id(3)).unwrap_err();
    assert!(e.0.contains("couldn't be saved"), "{e}");
    assert_eq!(w.chain.get(&service, "me").as_deref(), Some(other.as_str()));
}

#[test]
fn a_lane_whose_account_has_no_saved_slot_keeps_its_login() {
    let (w, lane, service) = lane_world("safe-lane-noslot");
    let before = w.chain.get(&service, "me");
    w.chain.put(SAVED_SERVICE, &id(2), "");
    assert!(w.store.close_lane(&lane.name).is_err());
    assert_eq!(w.chain.get(&service, "me"), before);
}

struct Gate {
    inner: Arc<crate::accounts::fake::MemoryKeychain>,
    closed: std::sync::Mutex<bool>,
    opened: std::sync::Condvar,
    waiting: std::sync::atomic::AtomicBool,
}

impl crate::accounts::keychain::SecurityRunner for Gate {
    fn run(
        &self,
        args: &[String],
        stdin: Option<&[u8]>,
    ) -> Result<crate::accounts::keychain::SecurityOutput, crate::accounts::keychain::KeychainError>
    {
        let mut closed = self.closed.lock().unwrap();
        while *closed {
            self.waiting
                .store(true, std::sync::atomic::Ordering::SeqCst);
            closed = self.opened.wait(closed).unwrap();
        }
        drop(closed);
        self.inner.run(args, stdin)
    }
}

#[test]
fn the_list_is_read_while_a_switch_waits_on_the_keychain() {
    let gate = std::sync::OnceLock::new();
    let w = World::over("safe-snapshot", |chain| {
        let g = Arc::new(Gate {
            inner: chain,
            closed: std::sync::Mutex::new(false),
            opened: std::sync::Condvar::new(),
            waiting: std::sync::atomic::AtomicBool::new(false),
        });
        let _ = gate.set(g.clone());
        g
    });
    let gate = gate.get().unwrap().clone();
    w.signed_in(1, 1);
    w.answers_profile(1);
    w.saved(2, 1, LATER);
    w.store.sync().unwrap();
    *gate.closed.lock().unwrap() = true;
    std::thread::scope(|scope| {
        let switching = scope.spawn(|| w.store.switch_to(&id(2)));
        while !gate.waiting.load(std::sync::atomic::Ordering::SeqCst) {
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        let (tx, rx) = std::sync::mpsc::channel();
        let store = &w.store;
        scope.spawn(move || {
            let _ = tx.send(store.snapshot());
        });
        let snap = rx.recv_timeout(std::time::Duration::from_secs(2));
        *gate.closed.lock().unwrap() = false;
        gate.opened.notify_all();
        assert_eq!(
            snap.map(|s| s.active),
            Ok(Some(id(1))),
            "the list waited behind the switch"
        );
        assert!(switching.join().unwrap().is_ok());
    });
    assert_eq!(w.store.snapshot().active, Some(id(2)));
}
