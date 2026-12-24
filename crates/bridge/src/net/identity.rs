use super::crypto::sha256_hex;
use rustls::pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer};
use rustls_pki_types::pem::PemObject;
use std::path::Path;
use std::sync::Arc;

pub const P12: &str = "identity.p12";
pub const PASS: &str = "identity.pass";
pub const CERT_PEM: &str = "cert.pem";
pub const KEY_PEM: &str = "key.pem";
pub const NODE_CERT: &str = "node.pem";
pub const NODE_KEY: &str = "node.key";
const P256_KEY: usize = 32;
const OPTIONAL_PARTS: usize = 2;

pub struct BridgeIdentity {
    pub certificate: CertificateDer<'static>,
    key: PrivateKeyDer<'static>,
    pub fingerprint: String,
}

impl std::fmt::Debug for BridgeIdentity {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("BridgeIdentity")
            .field("fingerprint", &self.fingerprint)
            .finish_non_exhaustive()
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum IdentityError {
    Missing,
    Unreadable(String),
}

impl std::fmt::Display for IdentityError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            IdentityError::Missing => f.write_str(
                "no bridge certificate yet: the Swift app makes it when its phone bridge first starts",
            ),
            IdentityError::Unreadable(why) => write!(f, "the bridge certificate can't be read: {why}"),
        }
    }
}

impl std::error::Error for IdentityError {}

fn unreadable(why: impl std::fmt::Display) -> IdentityError {
    IdentityError::Unreadable(why.to_string())
}

fn with_a_full_key(pkcs8: &[u8]) -> Option<Vec<u8>> {
    let (algorithm, ec) = yasna::parse_der(pkcs8, |r| {
        r.read_sequence(|r| {
            r.next().read_u8()?;
            Ok((r.next().read_der()?, r.next().read_bytes()?))
        })
    })
    .ok()?;
    let (key, rest) = yasna::parse_der(&ec, |r| {
        r.read_sequence(|r| {
            r.next().read_u8()?;
            let key = r.next().read_bytes()?;
            let mut rest = Vec::new();
            for _ in 0..OPTIONAL_PARTS {
                rest.extend(r.read_optional(|r| r.read_der())?);
            }
            Ok((key, rest))
        })
    })
    .ok()?;
    let mut full = vec![0; P256_KEY.checked_sub(key.len()).filter(|n| *n > 0)?];
    full.extend(key);
    let ec = yasna::construct_der(|w| {
        w.write_sequence(|w| {
            w.next().write_u8(1);
            w.next().write_bytes(&full);
            for der in &rest {
                w.next().write_der(der);
            }
        })
    });
    Some(yasna::construct_der(|w| {
        w.write_sequence(|w| {
            w.next().write_u8(0);
            w.next().write_der(&algorithm);
            w.next().write_bytes(&ec);
        })
    }))
}

impl BridgeIdentity {
    pub fn exists(dir: &Path) -> bool {
        dir.join(P12).is_file() || (dir.join(CERT_PEM).is_file() && dir.join(KEY_PEM).is_file())
    }

    pub fn load_or_node(dir: &Path, node: Option<&Path>) -> Result<BridgeIdentity, IdentityError> {
        match Self::load(dir) {
            Err(IdentityError::Missing) => {}
            other => return other,
        }
        let node = node.ok_or(IdentityError::Missing)?;
        let (cert, key) = (node.join(NODE_CERT), node.join(NODE_KEY));
        if !cert.is_file() || !key.is_file() {
            return Err(IdentityError::Missing);
        }
        Self::from_files(&cert, &key)
    }

    pub fn load(dir: &Path) -> Result<BridgeIdentity, IdentityError> {
        if dir.join(P12).is_file() {
            return Self::from_p12(dir);
        }
        if dir.join(CERT_PEM).is_file() && dir.join(KEY_PEM).is_file() {
            return Self::from_pem(dir);
        }
        Err(IdentityError::Missing)
    }

    fn from_p12(dir: &Path) -> Result<BridgeIdentity, IdentityError> {
        let der = std::fs::read(dir.join(P12)).map_err(unreadable)?;
        let pass = std::fs::read_to_string(dir.join(PASS)).map_err(unreadable)?;
        let pfx = p12::PFX::parse(&der).map_err(|e| unreadable(format!("{P12}: {e:?}")))?;
        let pass = [pass.as_str(), pass.trim_end()]
            .into_iter()
            .find(|p| pfx.verify_mac(p))
            .ok_or_else(|| unreadable(format!("{PASS} doesn't open {P12}")))?;
        let cert = pfx
            .cert_x509_bags(pass)
            .map_err(|e| unreadable(format!("{e:?}")))?
            .into_iter()
            .next()
            .ok_or_else(|| unreadable("no certificate in identity.p12"))?;
        let key = pfx
            .key_bags(pass)
            .map_err(|e| unreadable(format!("{e:?}")))?
            .into_iter()
            .next()
            .ok_or_else(|| unreadable("no key in identity.p12"))?;
        let key = with_a_full_key(&key).unwrap_or(key);
        Self::new(
            CertificateDer::from(cert),
            PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(key)),
        )
    }

    fn from_pem(dir: &Path) -> Result<BridgeIdentity, IdentityError> {
        Self::from_files(&dir.join(CERT_PEM), &dir.join(KEY_PEM))
    }

    fn from_files(cert: &Path, key: &Path) -> Result<BridgeIdentity, IdentityError> {
        let cert = CertificateDer::from_pem_file(cert).map_err(unreadable)?;
        let key = PrivateKeyDer::from_pem_file(key).map_err(unreadable)?;
        Self::new(cert, key)
    }

    fn new(
        certificate: CertificateDer<'static>,
        key: PrivateKeyDer<'static>,
    ) -> Result<BridgeIdentity, IdentityError> {
        let identity = BridgeIdentity {
            fingerprint: sha256_hex(certificate.as_ref()),
            certificate,
            key,
        };
        identity.server_config()?;
        Ok(identity)
    }

    pub fn server_config(&self) -> Result<Arc<rustls::ServerConfig>, IdentityError> {
        let provider = Arc::new(rustls::crypto::ring::default_provider());
        let signer =
            rustls::crypto::ring::sign::any_supported_type(&self.key).map_err(unreadable)?;
        let certified = rustls::sign::CertifiedKey::new(vec![self.certificate.clone()], signer);
        let config = rustls::ServerConfig::builder_with_provider(provider)
            .with_protocol_versions(&[&rustls::version::TLS13, &rustls::version::TLS12])
            .map_err(unreadable)?
            .with_no_client_auth()
            .with_cert_resolver(Arc::new(OneCertificate(Arc::new(certified))));
        Ok(Arc::new(config))
    }
}

#[derive(Debug)]
struct OneCertificate(Arc<rustls::sign::CertifiedKey>);

impl rustls::server::ResolvesServerCert for OneCertificate {
    fn resolve(
        &self,
        _hello: rustls::server::ClientHello<'_>,
    ) -> Option<Arc<rustls::sign::CertifiedKey>> {
        Some(self.0.clone())
    }
}

#[cfg(test)]
#[path = "identity_tests.rs"]
pub(crate) mod tests;
