use super::*;
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use ring::signature::{UnparsedPublicKey, RSA_PKCS1_2048_8192_SHA256};
use serde_json::Value;
use std::path::PathBuf;
use std::process::Command;

struct Dir(PathBuf);

impl Dir {
    fn new(tag: &str) -> Dir {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos());
        let path =
            std::env::temp_dir().join(format!("nl-jwt-{tag}-{}-{nanos}", std::process::id()));
        std::fs::create_dir_all(&path).expect("dir");
        Dir(path)
    }
}

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn openssl(dir: &Dir, args: &[&str]) -> Option<Vec<u8>> {
    let out = Command::new("openssl")
        .args(args)
        .current_dir(&dir.0)
        .output()
        .ok()?;
    out.status.success().then_some(out.stdout)
}

fn pkcs8(dir: &Dir) -> Option<String> {
    let pem = openssl(
        dir,
        &[
            "genpkey",
            "-algorithm",
            "RSA",
            "-pkeyopt",
            "rsa_keygen_bits:2048",
        ],
    )?;
    String::from_utf8(pem)
        .ok()
        .filter(|p| p.starts_with("-----BEGIN PRIVATE KEY-----"))
}

fn public_der(dir: &Dir, pem: &str) -> Vec<u8> {
    std::fs::write(dir.0.join("key.pem"), pem).expect("write");
    openssl(
        dir,
        &[
            "rsa",
            "-in",
            "key.pem",
            "-RSAPublicKey_out",
            "-outform",
            "DER",
        ],
    )
    .expect("public key")
}

fn part(jwt: &str, index: usize) -> Vec<u8> {
    URL_SAFE_NO_PAD
        .decode(jwt.split('.').nth(index).expect("part"))
        .expect("base64url")
}

#[test]
fn the_token_verifies_with_iat_a_minute_back_and_exp_nine_minutes_on() {
    let dir = Dir::new("verify");
    let Some(pem) = pkcs8(&dir) else { return };
    let jwt = sign("123456", &pem, 1_800_000_000).expect("signed");
    assert_eq!(jwt.split('.').count(), 3);
    let header: Value = serde_json::from_slice(&part(&jwt, 0)).expect("header");
    assert_eq!(header, serde_json::json!({"alg": "RS256", "typ": "JWT"}));
    let claims: Value = serde_json::from_slice(&part(&jwt, 1)).expect("claims");
    assert_eq!(claims["iat"], 1_800_000_000u64 - 60);
    assert_eq!(claims["exp"], 1_800_000_000u64 + 540);
    assert_eq!(claims["iss"], 123456);
    let signed = jwt.rsplit_once('.').expect("signature").0;
    UnparsedPublicKey::new(&RSA_PKCS1_2048_8192_SHA256, public_der(&dir, &pem))
        .verify(signed.as_bytes(), &part(&jwt, 2))
        .expect("the signature verifies");
}

#[test]
fn a_traditional_rsa_key_signs_too() {
    let dir = Dir::new("rsa");
    let Some(pem) = pkcs8(&dir) else { return };
    std::fs::write(dir.0.join("k8.pem"), &pem).expect("write");
    let Some(old) = openssl(&dir, &["rsa", "-in", "k8.pem", "-traditional"]) else {
        return;
    };
    let old = String::from_utf8(old).expect("utf8");
    if !old.starts_with("-----BEGIN RSA PRIVATE KEY-----") {
        return;
    }
    assert!(sign("7", &old, 1_800_000_000).is_ok());
}

#[test]
fn bad_input_is_refused_without_echoing_the_key() {
    let dir = Dir::new("bad");
    let Some(pem) = pkcs8(&dir) else { return };
    assert!(sign("../x", &pem, 1_800_000_000).is_err());
    assert!(sign("", &pem, 1_800_000_000).is_err());
    assert!(sign("1", &pem, 10).is_err());
    let secret = "-----BEGIN PRIVATE KEY-----\nc2VjcmV0LXZhbHVl\n-----END PRIVATE KEY-----";
    let error = sign("1", secret, 1_800_000_000).expect_err("not a key");
    assert!(!format!("{error:?}{error}").contains("c2VjcmV0"));
    assert!(sign("1", "not a key", 1_800_000_000).is_err());
    assert!(sign("1", &"x".repeat(40_000), 1_800_000_000).is_err());
}
