use super::tests_support::*;
use super::*;
use crate::lanes::service_for;
use serde_json::Value;

fn world(tag: &str) -> (World, crate::lanes::Lane, String) {
    let w = World::new(tag);
    w.signed_in(1, 1);
    w.answers_profile(1);
    w.saved(2, 1, LATER);
    w.saved(3, 1, LATER);
    w.tmp.write("home/.claude/settings.json", "{}");
    w.store.sync().unwrap();
    let lane = w.store.open_lane(&id(2)).unwrap();
    let service = service_for(&lane.path).unwrap();
    (w, lane, service)
}

fn lane_item(w: &World, service: &str) -> Value {
    serde_json::from_str(&w.chain.get(service, "me").unwrap_or_default()).unwrap_or(Value::Null)
}

fn lane_config(lane: &crate::lanes::Lane) -> String {
    std::fs::read_to_string(std::path::Path::new(&lane.path).join(".claude.json"))
        .unwrap_or_default()
}

#[test]
fn switching_main_to_a_lanes_account_hands_the_lane_the_main_login() {
    let (w, lane, service) = world("swap-ok");
    w.chain.put(
        &service,
        "me",
        &json!({"claudeAiOauth": oauth(2, 2, LATER), "mcpOAuth": {"m": 1}}).to_string(),
    );
    w.answers_profile(2);

    let done = w
        .store
        .switch_swapping(&id(2), None, &SwitchWhy::USER)
        .unwrap();

    assert_eq!(
        done.lane_move,
        Some(LaneMove {
            lane: lane.name.clone(),
            from: id(2),
            to: id(1)
        })
    );
    assert_eq!(done.snapshot.active, Some(id(2)));
    assert_eq!(
        w.live_item()["claudeAiOauth"]["accessToken"],
        "test-access-2-2",
        "main took the lane's newer login"
    );
    assert_eq!(
        w.live_item()["mcpOAuth"],
        json!({"srv": {"accessToken": "test-mcp"}}),
        "only claudeAiOauth is replaced"
    );
    let held = lane_item(&w, &service);
    assert_eq!(held["claudeAiOauth"]["accessToken"], "test-access-1-1");
    assert_eq!(held["mcpOAuth"], json!({"m": 1}));
    assert!(lane_config(&lane).contains(&email(1)));
    assert!(w.config_text().contains(&email(2)));
    let lanes = w.store.lanes();
    assert_eq!(
        (lanes[0].account_id.as_str(), lanes[0].email.as_str()),
        (id(1).as_str(), email(1).as_str())
    );
    assert_eq!(
        w.saved_item(2)["claudeAiOauth"]["refreshToken"],
        "test-refresh-2-2"
    );
    assert_eq!(w.token_requests(), 0, "no token was refreshed");
    let actions: Vec<_> = of(&w.sink, "lane.changed")
        .iter()
        .filter_map(|e| text(e, "action"))
        .collect();
    assert_eq!(actions, ["created", "switched"]);
    assert_eq!(
        switched(&w.sink).pop().and_then(|e| text(&e, "to")),
        Some(id(2))
    );
}

#[test]
fn without_a_main_login_the_lane_falls_back_to_a_free_account() {
    let w = World::new("swap-fallback");
    w.tmp.write("home/.claude.json", "{}");
    w.tmp.write("home/.claude/settings.json", "{}");
    w.saved(2, 1, LATER);
    w.saved(3, 1, LATER);
    w.saved(4, 1, LATER);
    let lane = w.store.open_lane(&id(2)).unwrap();
    w.store.open_lane(&id(3)).unwrap();

    let done = w
        .store
        .switch_swapping(&id(2), None, &SwitchWhy::USER)
        .unwrap();

    assert_eq!(done.lane_move.map(|m| m.to), Some(id(4)));
    assert_eq!(w.store.snapshot().active, Some(id(2)));
    let held = lane_item(&w, &service_for(&lane.path).unwrap());
    assert_eq!(held["claudeAiOauth"]["accessToken"], "test-access-4-1");
}

#[test]
fn with_nothing_to_hand_over_the_switch_says_why_and_changes_nothing() {
    let w = World::new("swap-none");
    w.tmp.write("home/.claude.json", "{}");
    w.tmp.write("home/.claude/settings.json", "{}");
    w.saved(2, 1, LATER);
    let lane = w.store.open_lane(&id(2)).unwrap();
    let service = service_for(&lane.path).unwrap();
    let before = w.chain.get(&service, "me");

    let e = w
        .store
        .switch_swapping(&id(2), None, &SwitchWhy::USER)
        .unwrap_err();

    assert!(e.0.contains("no other signed-in account is free"), "{e}");
    assert_eq!(w.chain.get(&service, "me"), before);
    assert_eq!(w.store.lanes(), vec![lane]);
    assert!(w.chain.get(LIVE_SERVICE, "me").is_none());
}

#[test]
fn a_failure_part_way_puts_the_lane_back_and_leaves_main_signed_in() {
    let (w, lane, service) = world("swap-rollback");
    let live = w.chain.get(LIVE_SERVICE, "me");
    let held = w.chain.get(&service, "me");
    let config = lane_config(&lane);
    w.tmp.write("home/.claude.json", "{broken");

    let e = w
        .store
        .switch_swapping(&id(2), None, &SwitchWhy::USER)
        .unwrap_err();

    assert!(
        e.0.contains("claude.json"),
        "it failed on main's config: {e}"
    );
    assert!(!e.0.contains("couldn't be put back"), "{e}");
    let wrote = w
        .chain
        .calls()
        .iter()
        .filter(|c| c.iter().any(|a| a.contains(&service)))
        .count();
    assert!(wrote > 2, "the lane was written, then written back");
    assert_eq!(w.chain.get(LIVE_SERVICE, "me"), live, "main is untouched");
    assert_eq!(
        w.chain.get(&service, "me"),
        held,
        "the lane has its login back"
    );
    assert_eq!(w.store.lanes(), vec![lane.clone()]);
    assert_eq!(lane_config(&lane), config);
    assert_eq!(w.store.snapshot().active, Some(id(1)));
    assert!(of(&w.sink, "lane.changed")
        .iter()
        .all(|e| text(e, "action").as_deref() != Some("switched")));
}

#[test]
fn an_account_outside_every_lane_switches_the_plain_way() {
    let (w, _, _) = world("swap-plain");
    let done = w
        .store
        .switch_swapping(&id(3), None, &SwitchWhy::USER)
        .unwrap();
    assert_eq!(done.lane_move, None);
    assert_eq!(done.snapshot.active, Some(id(3)));
}

#[test]
fn the_heir_is_the_main_login_else_the_first_free_signed_in_account() {
    let acct = |n: u8, needs_login: bool| ClaudeAccount {
        id: id(n),
        email: email(n),
        plan: String::new(),
        needs_login,
        organization: None,
    };
    let lane = |n: u8| crate::lanes::Lane {
        name: format!("l{n}"),
        path: String::new(),
        account_id: id(n),
        email: email(n),
        folder: None,
        temporary: false,
    };
    let list = [
        acct(1, false),
        acct(2, false),
        acct(3, true),
        acct(4, false),
        acct(5, false),
    ];
    let lanes = [lane(2), lane(4)];
    assert_eq!(lane_heir(&list, Some(&id(1)), &lanes, &id(2)), Some(id(1)));
    assert_eq!(lane_heir(&list, None, &lanes, &id(2)), Some(id(1)));
    assert_eq!(lane_heir(&list, Some(&id(3)), &lanes, &id(2)), Some(id(1)));
    assert_eq!(lane_heir(&list[1..2], Some(&id(1)), &lanes, &id(2)), None);
    assert_eq!(lane_heir(&list[..3], None, &[lane(1)], &id(2)), None);
    assert_eq!(lane_heir(&list, Some(&id(5)), &lanes, &id(2)), Some(id(5)));
    assert_eq!(lane_heir(&list, Some(&id(4)), &lanes, &id(2)), Some(id(1)));
    assert_eq!(
        lane_heir(&list, Some(&id(1)), &[lane(1), lane(2)], &id(2)),
        Some(id(4))
    );
}

fn swap(lane: &crate::lanes::Lane, to: u8, before: Option<u8>) -> LaneSwap {
    LaneSwap {
        to: id(to),
        lane: lane.name.clone(),
        before: before.map(id),
    }
}

fn two_lanes(tag: &str) -> (World, crate::lanes::Lane, crate::lanes::Lane) {
    let w = World::new(tag);
    w.signed_in(1, 1);
    w.answers_profile(1);
    w.saved(2, 1, LATER);
    w.saved(3, 1, LATER);
    w.saved(4, 1, LATER);
    w.tmp.write("home/.claude/settings.json", "{}");
    w.store.sync().unwrap();
    let two = w.store.open_lane(&id(2)).unwrap();
    let three = w.store.open_lane(&id(3)).unwrap();
    (w, two, three)
}

#[test]
fn a_lane_is_never_handed_the_account_another_lane_already_holds() {
    let (w, two, three) = two_lanes("swap-two-lanes");
    w.signed_in(3, 2);
    w.answers_profile(3);
    let live = w.chain.get(LIVE_SERVICE, "me");
    let held = w.chain.get(&service_for(&two.path).unwrap(), "me");

    let e = w
        .store
        .switch_swapping(&id(2), Some(&swap(&two, 3, Some(3))), &SwitchWhy::USER)
        .unwrap_err();

    assert!(e.0.contains("no other signed-in account is free"), "{e}");
    assert_eq!(w.chain.get(LIVE_SERVICE, "me"), live);
    assert_eq!(w.chain.get(&service_for(&two.path).unwrap(), "me"), held);
    assert_eq!(w.store.lanes(), vec![two.clone(), three]);

    let done = w
        .store
        .switch_swapping(&id(2), None, &SwitchWhy::USER)
        .unwrap();
    assert_eq!(done.lane_move.map(|m| m.to), Some(id(4)));
    let held_by: Vec<_> = w
        .store
        .lanes()
        .iter()
        .map(|l| l.account_id.clone())
        .collect();
    assert_eq!(held_by, [id(4), id(3)]);
}

#[test]
fn a_failed_profile_write_puts_the_lane_back_and_leaves_main_alone() {
    let (w, lane, service) = world("swap-profile");
    let live = w.chain.get(LIVE_SERVICE, "me");
    let held = w.chain.get(&service, "me");
    let list = w.store.saved_list();
    std::fs::write(
        std::path::Path::new(&lane.path).join(".claude.json"),
        "{broken",
    )
    .unwrap();

    let e = w
        .store
        .switch_swapping(&id(2), None, &SwitchWhy::USER)
        .unwrap_err();

    assert!(e.0.contains("lane's profile"), "{e}");
    assert_eq!(
        w.chain.get(&service, "me"),
        held,
        "the lane has its login back"
    );
    assert_eq!(w.chain.get(LIVE_SERVICE, "me"), live, "main is untouched");
    assert_eq!(w.store.lanes(), vec![lane]);
    assert_eq!(w.store.snapshot().active, Some(id(1)));
    assert_eq!(w.store.saved_list(), list);
    assert!(of(&w.sink, "lane.changed")
        .iter()
        .all(|e| text(e, "action").as_deref() != Some("switched")));
}

#[test]
fn a_lane_without_a_login_is_refused_before_main_is_touched() {
    let (w, lane, service) = world("swap-signed-out");
    w.chain
        .put(&service, "me", &json!({"mcpOAuth": {"m": 1}}).to_string());
    let live = w.chain.get(LIVE_SERVICE, "me");
    let held = w.chain.get(&service, "me");

    let e = w
        .store
        .switch_swapping(&id(2), None, &SwitchWhy::USER)
        .unwrap_err();

    assert!(e.0.contains("is signed out"), "{e}");
    assert_eq!(w.chain.get(LIVE_SERVICE, "me"), live);
    assert_eq!(w.chain.get(&service, "me"), held);
    assert_eq!(w.store.lanes(), vec![lane]);
    assert_eq!(w.store.snapshot().active, Some(id(1)));
    assert_eq!(w.token_requests(), 0);
}

#[test]
fn a_lane_signed_in_as_someone_else_is_refused_before_main_is_touched() {
    let (w, lane, service) = world("swap-other-login");
    w.chain.put(
        &service,
        "me",
        &json!({"claudeAiOauth": oauth(3, 9, LATER)}).to_string(),
    );
    w.answers_profile(3);
    let live = w.chain.get(LIVE_SERVICE, "me");
    let saved = w.chain.get(SAVED_SERVICE, &id(2));

    let e = w
        .store
        .switch_swapping(&id(2), None, &SwitchWhy::USER)
        .unwrap_err();

    assert!(e.0.contains("couldn't be saved"), "{e}");
    assert_eq!(w.chain.get(LIVE_SERVICE, "me"), live);
    assert_eq!(w.chain.get(SAVED_SERVICE, &id(2)), saved);
    assert_eq!(w.store.lanes(), vec![lane]);
}

#[test]
fn a_consented_swap_runs_only_while_main_and_the_lane_are_as_they_were() {
    let (w, lane, _) = world("swap-consented");
    let ok = swap(&lane, 1, Some(1));
    let live = w.chain.get(LIVE_SERVICE, "me");

    for stale in [
        LaneSwap {
            lane: "elsewhere".into(),
            ..ok.clone()
        },
        LaneSwap {
            before: None,
            ..ok.clone()
        },
        LaneSwap {
            before: Some(id(3)),
            ..ok.clone()
        },
    ] {
        let e = w
            .store
            .switch_swapping(&id(2), Some(&stale), &SwitchWhy::USER)
            .unwrap_err();
        assert!(e.0.contains("Ask again"), "{e}");
        assert_eq!(w.chain.get(LIVE_SERVICE, "me"), live);
        assert_eq!(w.store.lanes(), vec![lane.clone()]);
    }

    let done = w
        .store
        .switch_swapping(&id(2), Some(&ok), &SwitchWhy::USER)
        .unwrap();
    assert_eq!(done.lane_move.map(|m| m.to), Some(id(1)));
}

#[test]
fn a_consented_swap_for_an_account_that_left_its_lane_is_refused() {
    let (w, lane, _) = world("swap-left-lane");
    let live = w.chain.get(LIVE_SERVICE, "me");

    let e = w
        .store
        .switch_swapping(&id(3), Some(&swap(&lane, 1, Some(1))), &SwitchWhy::USER)
        .unwrap_err();

    assert!(e.0.contains("Ask again"), "{e}");
    assert_eq!(w.chain.get(LIVE_SERVICE, "me"), live);
    assert_eq!(w.store.snapshot().active, Some(id(1)));
}

#[test]
fn a_lane_that_cannot_be_checked_offline_is_never_saved_under_the_account() {
    let (w, lane, service) = world("swap-offline");
    w.chain.put(
        &service,
        "me",
        &json!({"claudeAiOauth": oauth(3, 9, LATER)}).to_string(),
    );
    let live = w.chain.get(LIVE_SERVICE, "me");
    let saved = w.chain.get(SAVED_SERVICE, &id(2));

    let e = w
        .store
        .switch_swapping(&id(2), None, &SwitchWhy::USER)
        .unwrap_err();

    assert!(
        e.0.contains(&format!(
            "Couldn't check the {} lane's login: no connection. Try again when online.",
            lane.name
        )),
        "{e}"
    );
    assert!(!e.0.contains("another account"), "{e}");
    assert_eq!(w.chain.get(SAVED_SERVICE, &id(2)), saved);
    assert_eq!(w.chain.get(LIVE_SERVICE, "me"), live);
    assert_eq!(w.store.lanes(), vec![lane]);
}

struct Rotate {
    inner: Arc<crate::accounts::fake::MemoryKeychain>,
    armed: std::sync::Mutex<Option<(String, String)>>,
}

impl crate::accounts::keychain::SecurityRunner for Rotate {
    fn run(
        &self,
        args: &[String],
        stdin: Option<&[u8]>,
    ) -> Result<crate::accounts::keychain::SecurityOutput, crate::accounts::keychain::KeychainError>
    {
        let reads_saved = args.first().map(String::as_str) == Some("find-generic-password")
            && args.iter().any(|a| a == SAVED_SERVICE)
            && args.iter().any(|a| *a == id(2));
        if reads_saved {
            if let Some((service, value)) = self.armed.lock().unwrap().take() {
                self.inner.put(&service, "me", &value);
            }
        }
        self.inner.run(args, stdin)
    }
}

#[test]
fn a_rollback_puts_back_the_login_the_lane_held_when_it_was_saved() {
    let rotate = std::sync::OnceLock::new();
    let w = World::over("swap-rotated", |chain| {
        let r = Arc::new(Rotate {
            inner: chain,
            armed: std::sync::Mutex::new(None),
        });
        let _ = rotate.set(r.clone());
        r
    });
    let rotate = rotate.get().unwrap().clone();
    w.signed_in(1, 1);
    w.answers_profile(1);
    w.saved(2, 1, LATER);
    w.tmp.write("home/.claude/settings.json", "{}");
    w.store.sync().unwrap();
    let lane = w.store.open_lane(&id(2)).unwrap();
    let service = service_for(&lane.path).unwrap();
    w.answers_profile(2);
    let rotated = json!({"claudeAiOauth": oauth(2, 2, LATER)}).to_string();
    *rotate.armed.lock().unwrap() = Some((service.clone(), rotated));
    w.tmp.write("home/.claude.json", "{broken");

    let e = w
        .store
        .switch_swapping(&id(2), None, &SwitchWhy::USER)
        .unwrap_err();

    assert!(e.0.contains("claude.json"), "{e}");
    assert_eq!(
        lane_item(&w, &service)["claudeAiOauth"]["accessToken"],
        "test-access-2-2",
        "the rotated login is back, not the one read before it rotated"
    );
    assert_eq!(
        w.saved_item(2)["claudeAiOauth"]["accessToken"],
        "test-access-2-2"
    );
}

#[cfg(unix)]
struct AfterLive {
    inner: Arc<crate::accounts::fake::MemoryKeychain>,
    then: std::sync::Mutex<Option<Box<dyn FnOnce() + Send>>>,
}

#[cfg(unix)]
impl crate::accounts::keychain::SecurityRunner for AfterLive {
    fn run(
        &self,
        args: &[String],
        stdin: Option<&[u8]>,
    ) -> Result<crate::accounts::keychain::SecurityOutput, crate::accounts::keychain::KeychainError>
    {
        let out = self.inner.run(args, stdin);
        let writes_live = args.first().map(String::as_str) == Some("-i")
            && String::from_utf8_lossy(stdin.unwrap_or_default())
                .contains(&format!("-s \"{LIVE_SERVICE}\""));
        if writes_live {
            if let Some(then) = self.then.lock().unwrap().take() {
                then();
            }
        }
        out
    }
}

#[cfg(unix)]
#[test]
fn a_swap_that_happened_is_reported_even_if_the_list_cannot_be_saved() {
    use std::os::unix::fs::PermissionsExt;
    let hook = std::sync::OnceLock::new();
    let w = World::over("swap-list-fails", |chain| {
        let r = Arc::new(AfterLive {
            inner: chain,
            then: std::sync::Mutex::new(None),
        });
        let _ = hook.set(r.clone());
        r
    });
    let hook = hook.get().unwrap().clone();
    w.signed_in(1, 1);
    w.answers_profile(1);
    w.saved(2, 1, LATER);
    w.tmp.write("home/.claude/settings.json", "{}");
    w.store.sync().unwrap();
    let lane = w.store.open_lane(&id(2)).unwrap();
    w.answers_profile(2);
    let db = crate::store::db_path(&w.tmp.path("data"));
    *hook.then.lock().unwrap() = Some(Box::new(move || {
        std::fs::set_permissions(&db, std::fs::Permissions::from_mode(0o444)).unwrap();
    }));

    let done = w
        .store
        .switch_swapping(&id(2), None, &SwitchWhy::USER)
        .unwrap();

    assert_eq!(done.lane_move.map(|m| m.to), Some(id(1)));
    assert_eq!(w.store.lanes()[0].account_id, id(1));
    assert_ne!(w.store.lanes(), vec![lane]);
    let switched: Vec<_> = of(&w.sink, "lane.changed")
        .into_iter()
        .filter(|e| text(e, "action").as_deref() == Some("switched"))
        .map(|e| e.outcome)
        .collect();
    assert_eq!(
        switched,
        [notchling_events::spec::Outcome::Ok],
        "the swap that happened is told once, as done"
    );
}
