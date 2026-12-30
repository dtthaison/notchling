use super::*;
use crate::accounts_ops_tests::{profile, slot, world, World, ID2};
use notchling_engine::accounts::claude::SAVED_SERVICE;
use notchling_engine::accounts::fake::{MemoryKeychain, ScriptedHttp};
use notchling_engine::accounts::http::{PROFILE_URL, TOKEN_URL, USAGE_URL};
use notchling_engine::lanes::service_for;
use notchling_engine::limits::sources::ClaudeSource;

const USAGE: &str = r#"{"five_hour":{"utilization":42.0,"resets_at":"2027-01-15T10:00:00Z"},"seven_day":{"utilization":100.0,"resets_at":"2027-01-19T10:00:00Z"}}"#;
const EXPIRED: &str = r#"{"claudeAiOauth":{"accessToken":"old","expiresAt":1000}}"#;
const FRESH: &str = r#"{"claudeAiOauth":{"accessToken":"fresh","expiresAt":4000000000000}}"#;

struct Rig {
    w: World,
    chain: Arc<MemoryKeychain>,
    http: Arc<ScriptedHttp>,
    service: String,
}

fn rig(tag: &str) -> Rig {
    let chain = Arc::new(MemoryKeychain::new());
    let http = Arc::new(ScriptedHttp::new());
    let w = world(tag, true, chain.clone(), http.clone());
    let lane = w.d.0.join("lanes/two").to_string_lossy().into_owned();
    let service = service_for(&lane).unwrap();
    chain.put(&service, "me", EXPIRED);
    chain.put(SAVED_SERVICE, ID2, &slot(ID2, "two@example.com", "2"));
    std::fs::create_dir_all(w.d.0.join("data/daemon")).unwrap();
    std::fs::write(
        w.d.0.join("data/daemon/accounts.json"),
        format!(r#"[{{"id":"{ID2}","email":"two@example.com","plan":"Team","needsLogin":true}}]"#),
    )
    .unwrap();
    std::fs::write(
        w.d.0.join("data/lanes.json"),
        serde_json::json!([{"name": "two", "path": lane, "accountID": ID2, "email": "two@example.com"}])
            .to_string(),
    )
    .unwrap();
    Rig {
        w,
        chain,
        http,
        service,
    }
}

fn limits(r: &Rig) -> ClaudeLimits {
    ClaudeLimits::new(r.w.flag.clone(), r.w.ops.store()).with_clock(Arc::new(|| 1_800_000_000.0))
}

#[test]
fn a_login_claude_code_renewed_reads_at_once_with_its_used_up_week() {
    let r = rig("desk-renewed");
    let limits = limits(&r);
    assert_eq!(limits.read_login(ID2), Check::Expired);
    r.chain.put(&r.service, "me", FRESH);
    r.http.answer(USAGE_URL, 200, USAGE);
    r.http
        .answer(PROFILE_URL, 200, &profile(ID2, "two@example.com"));
    assert_eq!(limits.read_login(ID2), Check::Good);
    let used = limits.usage(ID2).unwrap();
    assert_eq!(used.week.map(|w| w.percent), Some(100.0));
    assert!(r.w.ops.store().saved_list().iter().all(|a| !a.needs_login));
    assert!(!r.http.seen().iter().any(|(url, _)| url == TOKEN_URL));
}

#[test]
fn a_read_with_no_answer_says_nothing_about_the_login() {
    let r = rig("desk-offline");
    r.chain.put(&r.service, "me", FRESH);
    assert!(matches!(limits(&r).read_login(ID2), Check::Unreadable(_)));
}
