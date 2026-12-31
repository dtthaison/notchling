use super::gate::{classify, Class};
use super::{
    api::system_clock,
    app_jwt,
    http::JSON,
    timestamp, token_text,
    types::{Error, Repo},
    Backoff,
};
use base64::{engine::general_purpose::STANDARD, Engine as _};
use notchling_engine::forge::permission::{Gate, Permission};
use notchling_engine::providers::{
    http::{HttpClient, HttpRequest, Trust},
    http_real::TlsHttp,
};
use serde_json::{json, Value};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use zeroize::Zeroizing;

const API: &str = "https://api.github.com";
const TIMEOUT: Duration = Duration::from_secs(20);
const MAX_AGE: Duration = Duration::from_secs(50 * 60);
const READY: &str = "mutation($id:ID!){markPullRequestReadyForReview(input:{pullRequestId:$id}){pullRequest{id isDraft}}}";

pub struct Token(Zeroizing<String>, String);

impl Token {
    fn new(text: &str, project: &str) -> Result<Self, Error> {
        token_text::check(text)?;
        Ok(Self(Zeroizing::new(text.to_string()), project.to_string()))
    }

    pub fn basic(&self) -> Zeroizing<String> {
        let value = Zeroizing::new(format!("x-access-token:{}", *self.0));
        Zeroizing::new(STANDARD.encode(value.as_bytes()))
    }

    pub fn reveal(&self) -> Zeroizing<String> {
        self.0.clone()
    }

    pub fn appears_in(&self, text: &str) -> bool {
        text.contains(self.0.as_str()) || text.contains(self.basic().as_str())
    }
}

pub struct WriteResponse {
    pub status: u16,
    pub body: Vec<u8>,
}

pub trait WriteTransport: Send + Sync {
    fn send(
        &self,
        method: &'static str,
        path: &str,
        body: Option<&Value>,
        bearer: &str,
    ) -> Result<WriteResponse, Error>;
}

pub struct Https;

impl WriteTransport for Https {
    fn send(
        &self,
        method: &'static str,
        path: &str,
        body: Option<&Value>,
        bearer: &str,
    ) -> Result<WriteResponse, Error> {
        if !path.starts_with('/') || path.bytes().any(|b| !b.is_ascii_graphic() || b == b'#') {
            return Err(Error::Invalid("GitHub API path"));
        }
        let mut headers = vec![
            ("Accept".into(), JSON.into()),
            ("Content-Type".into(), "application/json".into()),
            ("User-Agent".into(), "Notchling".into()),
            ("X-GitHub-Api-Version".into(), "2022-11-28".into()),
        ];
        if !bearer.is_empty() {
            headers.insert(0, ("Authorization".into(), format!("Bearer {bearer}")));
        }
        let request = HttpRequest {
            method,
            url: format!("{API}{path}"),
            headers,
            body: body.map(|v| v.to_string().into_bytes()),
            timeout: TIMEOUT,
            trust: Trust::System,
        };
        let response = TlsHttp
            .send(&request)
            .map_err(|_| Error::Unavailable("GitHub HTTPS"))?;
        Ok(WriteResponse {
            status: response.status,
            body: response.body,
        })
    }
}

pub fn component(text: &str) -> String {
    let mut out = String::new();
    for b in text.bytes() {
        if b.is_ascii_alphanumeric() || b"-._~".contains(&b) {
            out.push(char::from(b));
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

pub fn repo_path(repo: &Repo, tail: &str) -> String {
    format!("/repos/{repo}{tail}")
}

struct Cached {
    organization: String,
    repo: Repo,
    until: Instant,
    token: Arc<Token>,
}

type Cache = Mutex<Option<Cached>>;

pub struct AppClient {
    transport: Arc<dyn WriteTransport>,
    cache: Cache,
    permissions: Value,
    installed: Mutex<Value>,
    gate: Option<Arc<dyn Gate>>,
}

fn locked(cache: &Cache) -> std::sync::MutexGuard<'_, Option<Cached>> {
    cache.lock().unwrap_or_else(|e| e.into_inner())
}

fn answer(response: WriteResponse) -> Result<Value, Error> {
    match response.status {
        204 => Ok(Value::Null),
        200..=299 if response.body.iter().all(u8::is_ascii_whitespace) => Ok(json!({})),
        200..=299 => match serde_json::from_slice(&response.body) {
            Ok(Value::Null) => Ok(json!({})),
            Ok(value) => Ok(value),
            Err(_) => Err(Error::Unreadable("GitHub write response")),
        },
        404 | 410 => Err(Error::NotFound),
        429 => Err(Error::RateLimited(Backoff::NONE)),
        403 if limited(&response.body) => Err(Error::RateLimited(Backoff::NONE)),
        status => Err(Error::Status(status)),
    }
}

fn limited(body: &[u8]) -> bool {
    String::from_utf8_lossy(body)
        .to_lowercase()
        .contains("rate limit")
}

impl AppClient {
    pub fn new(transport: Arc<dyn WriteTransport>) -> Self {
        Self {
            transport,
            cache: Mutex::default(),
            permissions: json!({"contents": "write", "pull_requests": "write", "issues": "write"}),
            installed: Mutex::default(),
            gate: None,
        }
    }

    pub fn with_gate(mut self, gate: Arc<dyn Gate>) -> Self {
        self.gate = Some(gate);
        self
    }

    pub fn with_permissions(mut self, permissions: Value) -> Self {
        self.permissions = permissions;
        self
    }

    pub fn installed(&self) -> Value {
        let installed = self.installed.lock();
        installed.unwrap_or_else(|e| e.into_inner()).clone()
    }

    pub fn forget(&self) {
        *locked(&self.cache) = None;
    }

    fn forget_token(&self, token: &Arc<Token>) {
        let mut cache = locked(&self.cache);
        if cache
            .as_ref()
            .is_some_and(|entry| Arc::ptr_eq(&entry.token, token))
        {
            *cache = None;
        }
    }

    pub fn token<E>(
        &self,
        repo: &Repo,
        keep_for: Duration,
        jwt: impl FnOnce() -> Result<Zeroizing<String>, E>,
        gate: impl Fn() -> Result<(), E>,
    ) -> Result<Arc<Token>, E>
    where
        E: From<Error>,
    {
        self.token_for("", repo, keep_for, jwt, gate)
    }

    pub fn token_for<E>(
        &self,
        organization: &str,
        repo: &Repo,
        keep_for: Duration,
        jwt: impl FnOnce() -> Result<Zeroizing<String>, E>,
        gate: impl Fn() -> Result<(), E>,
    ) -> Result<Arc<Token>, E>
    where
        E: From<Error>,
    {
        gate()?;
        if let Some(entry) = locked(&self.cache).as_ref().filter(|entry| {
            entry.organization == organization
                && entry.repo == *repo
                && entry.until.saturating_duration_since(Instant::now()) > keep_for
        }) {
            return Ok(entry.token.clone());
        }
        self.forget();
        let jwt = jwt()?;
        gate()?;
        let install =
            answer(
                self.transport
                    .send("GET", &repo_path(repo, "/installation"), None, &jwt)?,
            )?;
        let id = install["id"]
            .as_u64()
            .filter(|id| *id != 0)
            .ok_or(Error::Unreadable("GitHub App installation"))?;
        *self.installed.lock().unwrap_or_else(|e| e.into_inner()) = install["permissions"].clone();
        let request = json!({
            "repositories": [repo.name()],
            "permissions": self.permissions,
        });
        gate()?;
        let started = Instant::now();
        let mut response = answer(self.transport.send(
            "POST",
            &format!("/app/installations/{id}/access_tokens"),
            Some(&request),
            &jwt,
        )?)?;
        let token_text = match response["token"].take() {
            Value::String(text) => Zeroizing::new(text),
            _ => return Err(Error::Unreadable("installation token").into()),
        };
        let token = Arc::new(Token::new(&token_text, &repo.to_string())?);
        let expires = timestamp(response["expires_at"].as_str().unwrap_or_default())?;
        let until = (started + MAX_AGE).min(
            Instant::now()
                + Duration::from_secs(
                    expires
                        .saturating_sub(system_clock())
                        .min(MAX_AGE.as_secs()),
                ),
        );
        if until.saturating_duration_since(Instant::now()) <= keep_for {
            return Err(Error::Unreadable("installation token expiry").into());
        }
        gate()?;
        *locked(&self.cache) = Some(Cached {
            organization: organization.to_string(),
            repo: repo.clone(),
            until,
            token: token.clone(),
        });
        Ok(token)
    }

    pub fn request(
        &self,
        token: &Arc<Token>,
        method: &'static str,
        path: &str,
        body: Option<&Value>,
    ) -> Result<Value, Error> {
        match classify(method, path, body) {
            Class::Free => {}
            Class::Refused => {
                return Err(Error::Refused(
                    notchling_locale::github::permissions_off_unmapped(),
                ))
            }
            Class::Needs(Some(project), permission) => self.allow(&project, permission)?,
            Class::Needs(None, permission) => {
                let project = self.project_of(token).ok_or(Error::Refused(
                    notchling_locale::github::permissions_off_unmapped(),
                ))?;
                self.allow(&project, permission)?;
            }
        }
        let response = self
            .transport
            .send(method, path, body, &token.0)
            .and_then(answer);
        if matches!(response, Err(Error::Status(401))) {
            self.forget_token(token);
        }
        response
    }

    pub(crate) fn default_branch(
        &self,
        repo: &Repo,
        token: &Arc<Token>,
    ) -> Result<Option<String>, Error> {
        let info = self.request(token, "GET", &repo_path(repo, ""), None)?;
        Ok(info["default_branch"].as_str().map(str::to_owned))
    }

    fn project_of(&self, token: &Arc<Token>) -> Option<String> {
        Some(token.1.clone()).filter(|project| !project.is_empty())
    }

    pub fn permits(&self, repo: &Repo, permission: Permission) -> Result<(), Error> {
        self.allow(&repo.to_string(), permission)
    }

    fn allow(&self, project: &str, permission: Permission) -> Result<(), Error> {
        match &self.gate {
            Some(gate) if !gate.allows(project, permission) => {
                Err(Error::Refused(permission.off_text()))
            }
            _ => Ok(()),
        }
    }

    pub(crate) fn ready(&self, token: &Arc<Token>, repo: &Repo, node: &str) -> Result<(), Error> {
        self.allow(&repo.to_string(), Permission::Pr)?;
        let response = self.request(
            token,
            "POST",
            "/graphql",
            Some(&json!({
                "query": READY, "variables": {"id": node},
            })),
        )?;
        let pull = &response["data"]["markPullRequestReadyForReview"]["pullRequest"];
        if response.get("errors").is_some()
            || pull["id"].as_str() != Some(node)
            || pull["isDraft"].as_bool() != Some(false)
        {
            return Err(Error::Unreadable("GitHub ready response"));
        }
        Ok(())
    }

    pub fn jwt(app: &str, key: &str) -> Result<Zeroizing<String>, Error> {
        app_jwt::sign(app, key, system_clock())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::github::write_fake::{FakeWrite, FAKE_JWT, FAKE_OLD_TOKEN, FAKE_TOKEN};

    #[test]
    fn a_2xx_other_than_204_never_reads_as_no_content() {
        for body in [&b""[..], b"  ", b"null"] {
            let response = WriteResponse {
                status: 201,
                body: body.to_vec(),
            };
            assert_eq!(answer(response).unwrap(), json!({}));
        }
        let response = WriteResponse {
            status: 204,
            body: Vec::new(),
        };
        assert_eq!(answer(response).unwrap(), Value::Null);
    }

    #[test]
    fn a_token_of_either_shape_is_used_as_it_is() {
        for text in [FAKE_TOKEN, FAKE_OLD_TOKEN] {
            let client = AppClient::new(Arc::new(FakeWrite::new("owner/name").with_token(text)));
            let token = client
                .token::<Error>(
                    &Repo::parse("owner/name").unwrap(),
                    Duration::ZERO,
                    || Ok(Zeroizing::new(FAKE_JWT.to_string())),
                    || Ok(()),
                )
                .unwrap();
            assert_eq!(token.reveal().as_str(), text);
        }
    }

    #[test]
    fn a_token_is_found_in_text_whole_and_as_basic() {
        let token = Token::new(FAKE_TOKEN, "owner/name").unwrap();
        assert!(token.appears_in(&format!("log {FAKE_TOKEN}, end")));
        assert!(token.appears_in(&format!("Basic {}", token.basic().as_str())));
        assert!(!token.appears_in("an ordinary line"));
    }

    #[test]
    fn expiry_is_checked_on_lookup_without_a_background_token_handle() {
        let write = Arc::new(FakeWrite::new("owner/name"));
        let client = AppClient::new(write.clone());
        let repo = Repo::parse("owner/name").unwrap();
        let mint = || {
            client
                .token::<Error>(
                    &repo,
                    Duration::ZERO,
                    || Ok(Zeroizing::new(FAKE_JWT.to_string())),
                    || Ok(()),
                )
                .unwrap()
        };
        let token = mint();
        assert_eq!(Arc::weak_count(&token), 0);
        assert!(Arc::ptr_eq(&token, &mint()));
        locked(&client.cache).as_mut().unwrap().until = Instant::now();
        assert!(!Arc::ptr_eq(&token, &mint()));
        assert_eq!(write.mints(), 2);
    }
}
