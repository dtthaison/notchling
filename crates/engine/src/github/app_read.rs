use super::api::Api;
use super::cli::GhTransport;
use super::http::{GraphQl, Request, Response, Transport};
use super::types::{Error, Repo};
use std::sync::{Arc, Mutex};
use zeroize::Zeroizing;

pub trait ReadTokens: Send + Sync {
    fn token(&self, repo: &Repo) -> Option<Result<Zeroizing<String>, Error>>;
}

pub struct NoTokens;

impl ReadTokens for NoTokens {
    fn token(&self, _repo: &Repo) -> Option<Result<Zeroizing<String>, Error>> {
        None
    }
}

pub trait TokenTransport: Send + Sync {
    fn get_as(&self, request: &Request, token: Option<&str>) -> Result<Response, Error>;
    fn graphql_as(&self, request: &GraphQl, token: Option<&str>) -> Result<Response, Error>;
}

impl TokenTransport for GhTransport {
    fn get_as(&self, request: &Request, token: Option<&str>) -> Result<Response, Error> {
        GhTransport::get_as(self, request, token)
    }

    fn graphql_as(&self, request: &GraphQl, token: Option<&str>) -> Result<Response, Error> {
        GhTransport::graphql_as(self, request, token)
    }
}

pub struct AppReadTransport<T: TokenTransport> {
    inner: T,
    tokens: Arc<dyn ReadTokens>,
}

pub type AppRead = Api<AppReadTransport<GhTransport>>;

pub fn repo_of(path: &str) -> Option<Repo> {
    let mut parts = path.split('/');
    if parts.next() != Some("repos") {
        return None;
    }
    let owner = parts.next()?;
    let name = parts.next()?;
    Repo::parse(&format!("{owner}/{name}")).ok()
}

impl<T: TokenTransport> AppReadTransport<T> {
    pub fn new(inner: T, tokens: Arc<dyn ReadTokens>) -> AppReadTransport<T> {
        AppReadTransport { inner, tokens }
    }

    pub fn inner(&self) -> &T {
        &self.inner
    }

    fn with_token<V>(
        &self,
        repo: Option<Repo>,
        call: impl FnOnce(Option<&str>) -> Result<V, Error>,
    ) -> Result<V, Error> {
        match repo.and_then(|repo| self.tokens.token(&repo)) {
            None => call(None),
            Some(Err(error)) => Err(error),
            Some(Ok(token)) => call(Some(token.as_str())),
        }
    }
}

impl<T: TokenTransport> Transport for AppReadTransport<T> {
    fn get(&self, request: &Request) -> Result<Response, Error> {
        let repo = repo_of(&request.path);
        if repo.is_none() && request.path.starts_with("repos/") {
            return Err(Error::Invalid("a repository path"));
        }
        self.with_token(repo, |token| self.inner.get_as(request, token))
    }

    fn graphql(&self, request: &GraphQl) -> Result<Response, Error> {
        let repo = Repo::parse(&format!("{}/{}", request.owner, request.name)).ok();
        self.with_token(repo, |token| self.inner.graphql_as(request, token))
    }
}

impl AppRead {
    pub fn app(tokens: Arc<dyn ReadTokens>) -> AppRead {
        Api::new(AppReadTransport::new(GhTransport::new(), tokens))
    }
}

#[derive(Default)]
pub struct FakeTokenTransport {
    seen: Mutex<Vec<(String, Option<String>)>>,
}

impl FakeTokenTransport {
    pub fn seen(&self) -> Vec<(String, Option<String>)> {
        self.seen.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    fn push(&self, what: String, token: Option<&str>) {
        self.seen
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push((what, token.map(str::to_string)));
    }
}

impl TokenTransport for FakeTokenTransport {
    fn get_as(&self, request: &Request, token: Option<&str>) -> Result<Response, Error> {
        self.push(request.key(), token);
        Ok(Response::new(200, &[("etag", "\"e\"")], "[]"))
    }

    fn graphql_as(&self, request: &GraphQl, token: Option<&str>) -> Result<Response, Error> {
        self.push(format!("graphql {}/{}", request.owner, request.name), token);
        Ok(Response::new(200, &[], "{}"))
    }
}
