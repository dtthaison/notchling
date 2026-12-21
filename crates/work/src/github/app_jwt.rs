use super::types::Error;
use base64::{
    engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD},
    Engine as _,
};
use ring::{rand::SystemRandom, signature};
use serde_json::json;
use zeroize::Zeroizing;

pub fn valid_id(id: &str) -> bool {
    (1..=64).contains(&id.len())
        && id
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || b"._-".contains(&c))
}

pub fn sign(app_id: &str, key: &str, now: u64) -> Result<Zeroizing<String>, Error> {
    if !valid_id(app_id) || now < 60 || key.len() > 32 * 1024 {
        return Err(Error::Invalid("GitHub App credentials"));
    }
    let key = key.trim();
    let pkcs1 = key.starts_with("-----BEGIN RSA PRIVATE KEY-----");
    let (begin, end) = if pkcs1 {
        (
            "-----BEGIN RSA PRIVATE KEY-----",
            "-----END RSA PRIVATE KEY-----",
        )
    } else {
        ("-----BEGIN PRIVATE KEY-----", "-----END PRIVATE KEY-----")
    };
    let invalid = || Error::Invalid("GitHub App private key");
    let pem = key
        .strip_prefix(begin)
        .and_then(|k| k.strip_suffix(end))
        .ok_or_else(invalid)?;
    let encoded = Zeroizing::new(pem.split_ascii_whitespace().collect::<String>());
    let der = Zeroizing::new(STANDARD.decode(encoded.as_bytes()).map_err(|_| invalid())?);
    let pair = if pkcs1 {
        signature::RsaKeyPair::from_der(&der)
    } else {
        signature::RsaKeyPair::from_pkcs8(&der)
    }
    .map_err(|_| invalid())?;
    let header = URL_SAFE_NO_PAD.encode(br#"{"alg":"RS256","typ":"JWT"}"#);
    let iss = app_id
        .parse::<u64>()
        .map_or_else(|_| json!(app_id), |id| json!(id));
    let claims = URL_SAFE_NO_PAD.encode(
        json!({
            "iat": now - 60, "exp": now.saturating_add(540), "iss": iss
        })
        .to_string(),
    );
    let mut out = Zeroizing::new(format!("{header}.{claims}"));
    let mut sig = vec![0; pair.public().modulus_len()];
    pair.sign(
        &signature::RSA_PKCS1_SHA256,
        &SystemRandom::new(),
        out.as_bytes(),
        &mut sig,
    )
    .map_err(|_| Error::Unavailable("GitHub App signing failed"))?;
    out.push('.');
    URL_SAFE_NO_PAD.encode_string(sig, &mut out);
    Ok(out)
}

#[cfg(test)]
#[path = "app_jwt_tests.rs"]
mod tests;
