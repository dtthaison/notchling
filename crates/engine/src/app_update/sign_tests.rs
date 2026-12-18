use super::sign::{authority_of, identities, pick, same_team, sign_calls, team_of, verify_argv};
use std::path::Path;

const ME: &str = "Apple Development: Test Person (AB12CD34EF)";
const OTHER_HASH: &str = "0123456789ABCDEF0123456789ABCDEF01234567";
const MY_HASH: &str = "89ABCDEF0123456789ABCDEF0123456789ABCDEF";
const NONE_FOUND: &str = "     0 valid identities found\n";

fn described() -> String {
    [
        "Executable=/Applications/Notchling.app/Contents/MacOS/notchling-app",
        "Identifier=dev.notchling.app",
        "Authority=Apple Development: Test Person (AB12CD34EF)",
        "Authority=Apple Root CA",
        "TeamIdentifier=ZX98YW76VU",
    ]
    .join("\n")
}

fn adhoc() -> String {
    [
        "Identifier=notchling-app",
        "Signature=adhoc",
        "TeamIdentifier=not set",
    ]
    .join("\n")
}

fn listing() -> String {
    let other = format!("  1) {OTHER_HASH} \"Apple Development: B (QQ12QQ34QQ)\"");
    let mine = format!("  2) {MY_HASH} \"{ME}\"");
    format!("{other}\n{mine}\n     2 valid identities found\n")
}

fn identifier(call: &[String]) -> Option<&str> {
    let at = call.iter().position(|a| a == "--identifier")?;
    call.get(at + 1).map(String::as_str)
}

#[test]
fn the_team_and_authority_come_from_codesign() {
    assert_eq!(team_of(&described()).as_deref(), Some("ZX98YW76VU"));
    assert_eq!(authority_of(&described()).as_deref(), Some(ME));
    assert_eq!(team_of(&adhoc()), None);
    assert_eq!(authority_of(&adhoc()), None);
}

#[test]
fn identities_are_read_from_find_identity() {
    let found = identities(&listing());
    assert_eq!(found.len(), 2);
    assert_eq!(found[1].hash, MY_HASH);
    assert_eq!(found[1].name, ME);
    assert!(identities(NONE_FOUND).is_empty());
}

#[test]
fn the_installed_identity_is_picked_only_when_it_is_in_the_keychain() {
    let picked = pick(&described(), &listing()).map(|i| i.hash);
    assert_eq!(picked.as_deref(), Some(MY_HASH));
    assert_eq!(pick(&described(), NONE_FOUND), None);
    assert_eq!(pick(&adhoc(), &listing()), None);
}

#[test]
fn a_signed_update_must_carry_the_installed_or_the_release_team_and_an_unsigned_one_passes() {
    assert!(same_team(Some("ABCDE12345"), Some("ABCDE12345"), None).is_ok());
    assert!(same_team(Some("ABCDE12345"), Some("ZZZZZ99999"), None).is_err());
    assert!(same_team(Some("ABCDE12345"), None, None).is_ok());
    assert!(same_team(None, None, None).is_ok());
    assert!(same_team(None, Some("ABCDE12345"), None).is_err());
    assert!(same_team(None, Some("ABCDE12345"), Some("ABCDE12345")).is_ok());
    assert!(same_team(Some("ABCDE12345"), Some("ABCDE12345"), Some("OTHER")).is_err());
    let app = Path::new("Applications").join("Notchling.app");
    let verify = verify_argv(&app);
    assert_eq!(verify[1..4], ["--verify", "--deep", "--strict"]);
}

#[test]
fn signing_covers_the_daemon_the_helpers_then_the_app() {
    let app = Path::new("Applications").join("Notchling.app");
    let calls = sign_calls(&app, "HASH");
    assert_eq!(calls.len(), 4);
    for call in &calls {
        assert_eq!(call[0], "/usr/bin/codesign");
        assert!(call.windows(2).any(|w| w == ["--options", "runtime"]));
        assert!(call.iter().any(|a| a == "--timestamp=none"));
        let keep = "--preserve-metadata=entitlements,flags";
        assert!(call.iter().any(|a| a == keep));
        assert!(!call.iter().any(|a| a.contains("requirements")));
        assert!(call.windows(2).any(|w| w == ["--sign", "HASH"]));
    }
    let ids: Vec<Option<&str>> = calls.iter().map(|c| identifier(c)).collect();
    let want = [
        Some("dev.notchling.daemon"),
        Some("dev.notchling.ptyhost"),
        Some("dev.notchling.embed"),
        None,
    ];
    assert_eq!(ids, want);
    let last = calls[3].last().map(String::as_str);
    assert_eq!(last, app.to_str());
}
