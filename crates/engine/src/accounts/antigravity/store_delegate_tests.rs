use super::*;
use crate::accounts::antigravity::login::fake_login;
use crate::accounts::antigravity::store::SERVICE;
use crate::accounts::antigravity::store_tests::Rig;
use crate::accounts::antigravity::{AgyOutput, AgyRunner};
use crate::accounts::procs::{FakeApps, FakeProcs};
use crate::providers::AccountProvider;
use serde_json::json;

const PS: &str = "/bin/ps -axo etime=,command=";

struct Versions;

impl AgyRunner for Versions {
    fn run(&self, _job: &AgyJob, _cancel: &AtomicBool) -> AgyOutput {
        AgyOutput {
            exit: Some(0),
            stdout: b"1.5.22\n".to_vec(),
            ..AgyOutput::default()
        }
    }
}

fn with_refresh_token(login: &str, refresh: &str) -> String {
    let mut value: Value = serde_json::from_str(login).unwrap();
    value["token"]["refresh_token"] = json!(refresh);
    value.to_string()
}

fn a_login() -> String {
    with_refresh_token(&fake_login("1", "a@example.com", "ta"), "ra")
}

fn b_login() -> String {
    with_refresh_token(&fake_login("2", "b@example.com", "tb"), "rb-old")
}

fn bin() -> PathBuf {
    std::env::temp_dir().join("agy-bin-for-delegate-tests")
}

fn setup(tag: &str, verified: bool) -> Rig {
    let rig = Rig::with_procs(
        tag,
        FakeProcs::new().binary("agy", &bin()).answer(PS, ""),
        FakeApps::new(),
    );
    let mut rig = rig;
    rig.store
        .set_refresh(Arc::new(Versions), Arc::new(|_| None::<String>));
    rig.set_live(&b_login());
    rig.store.sync(false);
    rig.set_live(&a_login());
    rig.store.sync(false);
    rig.at(300.0);
    if verified {
        assert!(isolation::record(
            &rig.root,
            &isolation::key(&bin(), "1.5.22")
        ));
    }
    rig
}

#[test]
fn an_inactive_login_is_staged_in_a_private_home_and_held_until_released() {
    let rig = setup("claim", true);
    let staged = rig.store.delegate_claim("2").unwrap();
    assert_eq!(staged.email, "b@example.com");
    assert!(staged.root.starts_with(rig.root.join(DELEGATE_FOLDER)));
    let token = staged
        .home
        .join(".gemini/antigravity-cli/antigravity-oauth-token");
    assert_eq!(std::fs::read_to_string(&token).unwrap(), b_login());
    assert_eq!(rig.live().as_deref(), Some(a_login().as_str()));
    assert_eq!(rig.store.delegated(), vec!["2".to_string()]);
    assert_eq!(rig.store.delegate_claim("2"), Err(RefreshError::Busy));
    assert_eq!(rig.store.refresh_refusal("2"), Err(RefreshError::Busy));
    assert!(rig.store.switch_to("2").is_err());
    let rotated = with_refresh_token(&fake_login("2", "b@example.com", "tb2"), "rb-new");
    std::fs::write(&token, &rotated).unwrap();
    let report = rig.store.delegate_release("2").unwrap();
    assert_eq!(report["refresh_token_changed"], true);
    assert_eq!(report["rotation_saved"], true);
    assert_eq!(report["live_unchanged"], true);
    assert!(!report.to_string().contains("rb-new"));
    assert_eq!(
        rig.keychain.get(SERVICE, "2").as_deref(),
        Some(rotated.as_str())
    );
    assert!(!staged.root.exists());
    assert!(rig.store.delegated().is_empty());
    assert_eq!(
        rig.store.delegate_release("2"),
        Err(RefreshError::NoAccount)
    );
}

#[test]
fn the_active_login_is_never_staged() {
    let rig = setup("active", true);
    assert_eq!(rig.store.delegate_claim("1"), Err(RefreshError::Active));
    assert!(rig.store.delegated().is_empty());
}

#[test]
fn an_agy_not_proven_isolated_is_refused() {
    let rig = setup("unproven", false);
    assert_eq!(
        rig.store.delegate_claim("2"),
        Err(RefreshError::NotIsolated)
    );
    assert_eq!(scoped_home::sweep_in(&rig.root, DELEGATE_FOLDER), 0);
}

#[test]
fn a_login_changed_under_the_run_is_reported_and_not_written_back() {
    let rig = setup("changed", true);
    let staged = rig.store.delegate_claim("2").unwrap();
    rig.set_live(&with_refresh_token(&a_login(), "ra-other"));
    let rotated = with_refresh_token(&fake_login("2", "b@example.com", "tb2"), "rb-new");
    std::fs::write(
        staged
            .home
            .join(".gemini/antigravity-cli/antigravity-oauth-token"),
        &rotated,
    )
    .unwrap();
    assert_eq!(
        rig.store.delegate_release("2"),
        Err(RefreshError::LiveChanged)
    );
    assert!(!staged.root.exists());
}
