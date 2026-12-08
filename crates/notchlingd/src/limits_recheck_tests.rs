use super::*;
use crate::contract;
use notchling_engine::limits::report::{Bar, BarKind, Group, UsageReport};
use notchling_engine::limits::sources::{ProviderAccountInfo, ProviderSource};
use notchling_local_api::ErrorCode;
use std::sync::atomic::{AtomicUsize, Ordering};

struct Source {
    active: &'static str,
    now: Mutex<Option<UsageReport>>,
    after: Mutex<Option<UsageReport>>,
    syncs: Arc<AtomicUsize>,
    plain: Arc<AtomicUsize>,
}

impl ProviderSource for Source {
    fn sync_usage(&self) {
        self.plain.fetch_add(1, Ordering::SeqCst);
    }

    fn sync_usage_now(&self) {
        self.syncs.fetch_add(1, Ordering::SeqCst);
        if let Some(next) = self.after.lock().unwrap().take() {
            *self.now.lock().unwrap() = Some(next);
        }
    }

    fn accounts(&self) -> Vec<ProviderAccountInfo> {
        ["acc-work", "acc-far"]
            .into_iter()
            .map(|id| ProviderAccountInfo {
                id: id.into(),
                email: format!("{id}@example.invalid"),
                needs_login: false,
                switchable: true,
            })
            .collect()
    }

    fn active_id(&self) -> Option<String> {
        Some(self.active.into())
    }

    fn usage_report(&self, id: &str) -> Option<UsageReport> {
        if id == self.active {
            self.now.lock().unwrap().clone()
        } else {
            None
        }
    }

    fn switch_to(&self, _: &str) -> Result<(), String> {
        Ok(())
    }
}

fn report(fetched: f64, pool: &str, used: f64) -> UsageReport {
    UsageReport {
        fetched,
        groups: vec![Group {
            name: Some(pool.into()),
            bars: vec![Bar {
                label: "Week".into(),
                kind: BarKind::Week,
                percent: used,
                resets_at: Some(NOW + 7_200.0),
                projected: false,
            }],
        }],
    }
}

struct Setup {
    rig: Rig,
    syncs: Arc<AtomicUsize>,
    plain: Arc<AtomicUsize>,
}

fn setup(
    tag: &str,
    tool: &str,
    active: &'static str,
    before: Option<UsageReport>,
    after: Option<UsageReport>,
    far_in_work: bool,
) -> Setup {
    let rig = rig_seen(tag, ProviderRegistry::new(), Some(10.0));
    let kind = if tool == "codex" {
        Kind::Codex
    } else {
        Kind::Antigravity
    };
    notchling_engine::store::put_doc(
        &rig.data,
        kind.doc(),
        r#"{"accounts":[
            {"id":"acc-work","email":"alice@work-corp.com"},
            {"id":"acc-far","email":"bob@far-secret.com"}
        ]}"#,
    )
    .unwrap();
    let orgs = Organizations::new(&rig.data).with_home(&rig.home);
    orgs.set_organization(kind, "acc-work", &rig.work).unwrap();
    if far_in_work {
        orgs.set_organization(kind, "acc-far", &rig.work).unwrap();
    }
    let syncs = Arc::new(AtomicUsize::new(0));
    let plain = Arc::new(AtomicUsize::new(0));
    let source = Arc::new(Source {
        active,
        now: Mutex::new(before),
        after: Mutex::new(after),
        syncs: syncs.clone(),
        plain: plain.clone(),
    });
    let provider = if tool == "codex" {
        "codex"
    } else {
        "antigravity"
    };
    if tool == "codex" {
        rig.ops.limits.set_codex(source, Box::new(|| true));
    } else {
        rig.ops.limits.set_antigravity(source, Box::new(|| true));
    }
    rig.ops
        .limits
        .call(
            crate::limits_ops::LIMITS_SET_MODE,
            &json!({"provider": provider, "mode": "notify"}),
        )
        .unwrap();
    Setup { rig, syncs, plain }
}

fn hit(rig: &Rig, tool: &str, account: &str) {
    let mut args = json!({"tool": tool, "account": account,
        "hit": {"label": "weekly", "resetsIn": 3600}});
    if tool == "agy" {
        args["model"] = json!("gemini-4-carbon");
        args["hit"]["label"] = json!("individual");
    }
    rig.ops
        .limits
        .call(ops::DELEGATE_QUOTA, &args)
        .unwrap();
}

fn recheck(rig: &Rig, tool: &str) -> Result<Value, ApiError> {
    rig.ops
        .call(&caller(), ops::LIMITS_RECHECK, &json!({"tool": tool}))
}

fn stored(rig: &Rig, tool: Tool) -> usize {
    rig.ops.limits.delegate_hits(tool, NOW).len()
}

fn opaque(rig: &Rig, account: &str) -> String {
    rig.ops
        .opaque_account_id(ProviderId::ANTIGRAVITY, account)
        .unwrap()
}

#[test]
fn a_hit_is_cleared_when_a_fresh_reading_shows_room_in_its_pool() {
    let s = setup(
        "rc-clear",
        "agy",
        "acc-work",
        None,
        Some(report(NOW + 5.0, "Gemini Models", 13.0)),
        false,
    );
    hit(&s.rig, "agy", "acc-work");
    assert_eq!(stored(&s.rig, Tool::Agy), 1);
    let _bound = bind_identity(Some(who(true, "s1", Some(&s.rig.work))));
    let reply = recheck(&s.rig, "agy").unwrap();
    assert_eq!(reply["tool"], json!("agy"));
    assert_eq!(reply["fetchedAt"], json!(NOW + 5.0));
    let cleared = reply["cleared"].as_array().unwrap();
    assert_eq!(cleared.len(), 1, "{reply}");
    assert_eq!(cleared[0]["pool"], json!("Gemini Models"));
    assert_eq!(cleared[0]["model"], json!("gemini-4-carbon"));
    assert_eq!(cleared[0]["account"], json!(opaque(&s.rig, "acc-work")));
    assert!(reply["kept"].as_array().unwrap().is_empty(), "{reply}");
    assert_eq!(s.syncs.load(Ordering::SeqCst), 1);
    assert_eq!(s.plain.load(Ordering::SeqCst), 0);
    assert_eq!(stored(&s.rig, Tool::Agy), 0);
}

#[test]
fn a_hit_stays_when_the_pool_is_still_out() {
    let s = setup(
        "rc-out",
        "agy",
        "acc-work",
        None,
        Some(report(NOW + 5.0, "Gemini Models", 100.0)),
        false,
    );
    hit(&s.rig, "agy", "acc-work");
    let _bound = bind_identity(Some(who(true, "s1", Some(&s.rig.work))));
    let reply = recheck(&s.rig, "agy").unwrap();
    assert!(reply["cleared"].as_array().unwrap().is_empty(), "{reply}");
    let kept = reply["kept"].as_array().unwrap();
    assert_eq!(kept.len(), 1, "{reply}");
    assert_eq!(kept[0]["reason"], json!("pool_full"));
    assert_eq!(kept[0]["resetsAt"], json!(NOW + 3_600.0));
    assert_eq!(kept[0]["pool"], json!("Gemini Models"));
    assert_eq!(stored(&s.rig, Tool::Agy), 1);
}

#[test]
fn another_pool_being_full_does_not_keep_the_hit() {
    let mut mixed = report(NOW + 5.0, "Gemini Models", 13.0);
    mixed
        .groups
        .extend(report(NOW + 5.0, "Claude and GPT models", 100.0).groups);
    let s = setup("rc-mixed", "agy", "acc-work", None, Some(mixed), false);
    hit(&s.rig, "agy", "acc-work");
    let _bound = bind_identity(Some(who(true, "s1", Some(&s.rig.work))));
    let reply = recheck(&s.rig, "agy").unwrap();
    assert_eq!(reply["cleared"].as_array().unwrap().len(), 1, "{reply}");
    assert_eq!(stored(&s.rig, Tool::Agy), 0);
}

#[test]
fn a_hit_on_an_account_not_in_use_is_kept() {
    let s = setup(
        "rc-other-account",
        "agy",
        "acc-work",
        None,
        Some(report(NOW + 5.0, "Gemini Models", 13.0)),
        true,
    );
    hit(&s.rig, "agy", "acc-work");
    hit(&s.rig, "agy", "acc-far");
    let _bound = bind_identity(Some(who(true, "s1", Some(&s.rig.work))));
    let reply = recheck(&s.rig, "agy").unwrap();
    assert_eq!(reply["cleared"].as_array().unwrap().len(), 1, "{reply}");
    let kept = reply["kept"].as_array().unwrap();
    assert_eq!(kept.len(), 1, "{reply}");
    assert_eq!(kept[0]["reason"], json!("not_in_use"));
    assert_eq!(kept[0]["account"], json!(opaque(&s.rig, "acc-far")));
    assert_eq!(stored(&s.rig, Tool::Agy), 1);
}

#[test]
fn another_organizations_hits_are_not_listed_and_not_touched() {
    let s = setup(
        "rc-other-org",
        "agy",
        "acc-work",
        None,
        Some(report(NOW + 5.0, "Gemini Models", 13.0)),
        false,
    );
    hit(&s.rig, "agy", "acc-work");
    hit(&s.rig, "agy", "acc-far");
    let _bound = bind_identity(Some(who(true, "s1", Some(&s.rig.work))));
    let reply = recheck(&s.rig, "agy").unwrap();
    assert_eq!(reply["cleared"].as_array().unwrap().len(), 1, "{reply}");
    assert!(reply["kept"].as_array().unwrap().is_empty(), "{reply}");
    let text = reply.to_string();
    for planted in [
        "acc-work",
        "acc-far",
        "work-corp",
        "far-secret",
        opaque(&s.rig, "acc-far").as_str(),
    ] {
        assert!(!text.contains(planted), "{planted} leaked in {text}");
    }
    assert_eq!(stored(&s.rig, Tool::Agy), 1);
}

#[test]
fn an_account_in_use_of_another_organization_is_not_read() {
    let s = setup(
        "rc-active-far",
        "agy",
        "acc-far",
        None,
        Some(report(NOW + 5.0, "Gemini Models", 13.0)),
        false,
    );
    hit(&s.rig, "agy", "acc-work");
    let _bound = bind_identity(Some(who(true, "s1", Some(&s.rig.work))));
    let reply = recheck(&s.rig, "agy").unwrap();
    assert_eq!(s.syncs.load(Ordering::SeqCst), 0);
    assert_eq!(reply["fetchedAt"], Value::Null);
    assert!(reply["cleared"].as_array().unwrap().is_empty(), "{reply}");
    assert_eq!(reply["kept"][0]["reason"], json!("not_in_use"));
    assert!(recheck(&s.rig, "agy").is_ok(), "no reading, no wait");
    assert_eq!(stored(&s.rig, Tool::Agy), 1);
}

#[test]
fn a_reading_not_newer_than_the_hit_or_missing_keeps_it() {
    for (tag, after, reason) in [
        (
            "rc-older",
            Some(report(NOW - 10.0, "Gemini Models", 13.0)),
            "older_than_hit",
        ),
        ("rc-none", None, "no_reading"),
    ] {
        let s = setup(tag, "agy", "acc-work", None, after, false);
        hit(&s.rig, "agy", "acc-work");
        let _bound = bind_identity(Some(who(true, "s1", Some(&s.rig.work))));
        let reply = recheck(&s.rig, "agy").unwrap();
        assert!(reply["cleared"].as_array().unwrap().is_empty(), "{reply}");
        assert_eq!(reply["kept"][0]["reason"], json!(reason), "{reply}");
        assert_eq!(stored(&s.rig, Tool::Agy), 1);
    }
}

#[test]
fn a_reading_that_is_too_old_to_trust_keeps_the_hit() {
    let s = setup(
        "rc-stale",
        "agy",
        "acc-work",
        None,
        Some(report(NOW - 7_200.0, "Gemini Models", 13.0)),
        false,
    );
    hit(&s.rig, "agy", "acc-work");
    let _bound = bind_identity(Some(who(true, "s1", Some(&s.rig.work))));
    let reply = recheck(&s.rig, "agy").unwrap();
    assert_eq!(reply["kept"][0]["reason"], json!("stale"), "{reply}");
    assert_eq!(stored(&s.rig, Tool::Agy), 1);
}

#[test]
fn a_codex_hit_is_cleared_when_the_fresh_reading_has_room() {
    let s = setup(
        "rc-codex",
        "codex",
        "acc-work",
        None,
        Some(report(NOW + 5.0, "Codex", 20.0)),
        false,
    );
    hit(&s.rig, "codex", "acc-work");
    assert_eq!(stored(&s.rig, Tool::Codex), 1);
    let _bound = bind_identity(Some(who(true, "s1", Some(&s.rig.work))));
    let reply = recheck(&s.rig, "codex").unwrap();
    assert_eq!(reply["tool"], json!("codex"));
    assert_eq!(reply["cleared"].as_array().unwrap().len(), 1, "{reply}");
    assert_eq!(reply["cleared"][0]["pool"], json!("Codex"));
    assert_eq!(stored(&s.rig, Tool::Codex), 0);
}

#[test]
fn a_second_recheck_inside_a_minute_is_busy_with_the_wait() {
    let s = setup(
        "rc-busy",
        "agy",
        "acc-work",
        None,
        Some(report(NOW + 5.0, "Gemini Models", 13.0)),
        false,
    );
    let _bound = bind_identity(Some(who(true, "s1", Some(&s.rig.work))));
    recheck(&s.rig, "agy").unwrap();
    let err = recheck(&s.rig, "agy").unwrap_err();
    assert_eq!(err.data.as_ref().unwrap()["reason"], json!("busy"));
    let wait = err.data.as_ref().unwrap()["retryAfterMs"].as_u64().unwrap();
    assert!((1..=60_000).contains(&wait), "{wait}");
    let failure = contract::Failure::from_api(Some(ops::LIMITS_RECHECK), err);
    assert_eq!(failure.exit, contract::BUSY);
    assert_eq!(failure.retry_after_ms, Some(wait));
    assert_eq!(s.syncs.load(Ordering::SeqCst), 1);
}

#[test]
fn the_wait_is_per_tool_and_ends_after_a_minute() {
    let mut cooldown = recheck::Cooldown::default();
    assert_eq!(cooldown.take("agy", 100.0), Ok(()));
    assert_eq!(cooldown.take("agy", 130.0), Err(30_000));
    assert_eq!(cooldown.take("codex", 130.0), Ok(()));
    assert_eq!(cooldown.take("agy", 160.0), Ok(()));
}

#[test]
fn an_unknown_or_missing_tool_is_a_usage_error() {
    let s = setup("rc-usage", "agy", "acc-work", None, None, false);
    let _bound = bind_identity(Some(who(true, "s1", Some(&s.rig.work))));
    for args in [
        json!({"tool": "nope"}),
        json!({"tool": "claude"}),
        json!({}),
        json!({"tool": 5}),
    ] {
        let err = s
            .rig
            .ops
            .call(&caller(), ops::LIMITS_RECHECK, &args)
            .unwrap_err();
        assert_eq!(err.code, ErrorCode::BadRequest, "{args}");
        let failure = contract::Failure::from_api(Some(ops::LIMITS_RECHECK), err);
        assert_eq!(failure.exit, contract::BAD_REQUEST, "{args}");
    }
    assert_eq!(s.syncs.load(Ordering::SeqCst), 0);
}

#[test]
fn a_caller_without_a_verified_session_is_refused() {
    let s = setup("rc-nosession", "agy", "acc-work", None, None, false);
    let err = recheck(&s.rig, "agy").unwrap_err();
    let failure = contract::Failure::from_api(Some(ops::LIMITS_RECHECK), err);
    assert_eq!(failure.exit, contract::REFUSED);
    assert_eq!(failure.reason, "no_session");
    assert_eq!(s.syncs.load(Ordering::SeqCst), 0);
}

#[test]
fn the_op_is_an_agent_tier_act() {
    let s = setup("rc-spec", "agy", "acc-work", None, None, false);
    assert_eq!(
        s.rig.ops.spec(ops::LIMITS_RECHECK),
        Some(OpSpec::AGENT_ACTS)
    );
}
