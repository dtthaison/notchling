use super::{GithubHost, Jwt};
use crate::delivery::train::host::HostError;
use crate::github::api::system_clock;
use crate::github::write::{WriteResponse, WriteTransport};
use crate::github::write_fake::{FAKE_JWT, FAKE_TOKEN};
use crate::github::{Error, Repo};
use notchling_engine::bridge::net::files::iso8601;
use serde_json::{json, Value};
use std::sync::{Arc, Mutex};
use zeroize::Zeroizing;

pub const SLUG: &str = "o/n";

pub const A: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
pub const B: &str = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";
pub const C: &str = "cccccccccccccccccccccccccccccccccccccccc";
pub const D: &str = "dddddddddddddddddddddddddddddddddddddddd";

#[derive(Clone, Debug, PartialEq)]
pub struct Call {
    pub method: String,
    pub path: String,
    pub body: Option<Value>,
}

struct Route {
    method: &'static str,
    prefix: String,
    replies: Vec<(u16, Value)>,
    hits: usize,
}

#[derive(Default)]
struct Inner {
    calls: Vec<Call>,
    routes: Vec<Route>,
    mints: u32,
    minted: Option<Value>,
}

#[derive(Default)]
pub struct Script {
    inner: Mutex<Inner>,
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

impl Script {
    pub fn new() -> Arc<Script> {
        Arc::new(Script::default())
    }

    pub fn on(&self, method: &'static str, tail: &str, status: u16, body: Value) -> &Self {
        self.then(method, tail, vec![(status, body)])
    }

    pub fn then(&self, method: &'static str, tail: &str, replies: Vec<(u16, Value)>) -> &Self {
        let prefix = format!("/repos/{SLUG}{tail}");
        let mut inner = lock(&self.inner);
        inner
            .routes
            .retain(|r| !(r.method == method && r.prefix == prefix));
        inner.routes.push(Route {
            method,
            prefix,
            replies,
            hits: 0,
        });
        self
    }

    pub fn calls(&self) -> Vec<Call> {
        lock(&self.inner).calls.clone()
    }

    pub fn repo_calls(&self) -> Vec<(String, String)> {
        let prefix = format!("/repos/{SLUG}");
        self.calls()
            .into_iter()
            .filter_map(|c| {
                let tail = c.path.strip_prefix(&prefix)?.to_string();
                Some((c.method, tail))
            })
            .collect()
    }

    pub fn bodies(&self, method: &str, tail: &str) -> Vec<Value> {
        let path = format!("/repos/{SLUG}{tail}");
        self.calls()
            .into_iter()
            .filter(|c| c.method == method && c.path == path)
            .filter_map(|c| c.body)
            .collect()
    }

    pub fn minted(&self) -> Option<Value> {
        lock(&self.inner).minted.clone()
    }

    pub fn mints(&self) -> u32 {
        lock(&self.inner).mints
    }
}

fn reply(status: u16, body: &Value) -> Result<WriteResponse, Error> {
    let body = if body.is_null() {
        Vec::new()
    } else {
        body.to_string().into_bytes()
    };
    Ok(WriteResponse { status, body })
}

impl WriteTransport for Script {
    fn send(
        &self,
        method: &'static str,
        path: &str,
        body: Option<&Value>,
        bearer: &str,
    ) -> Result<WriteResponse, Error> {
        let mut inner = lock(&self.inner);
        let app = path.ends_with("/installation") || path.starts_with("/app/");
        if app {
            if bearer != FAKE_JWT {
                return reply(401, &json!({}));
            }
            if path.ends_with("/installation") {
                return reply(200, &json!({"id": 42}));
            }
            inner.mints += 1;
            inner.minted = body.cloned();
            let expires = iso8601(((system_clock() + 3600) * 1000) as i64);
            return reply(201, &json!({"token": FAKE_TOKEN, "expires_at": expires}));
        }
        if bearer != FAKE_TOKEN {
            return reply(401, &json!({}));
        }
        inner.calls.push(Call {
            method: method.into(),
            path: path.into(),
            body: body.cloned(),
        });
        let found = inner
            .routes
            .iter_mut()
            .filter(|r| r.method == method && path.starts_with(&r.prefix))
            .max_by_key(|r| r.prefix.len());
        match found {
            Some(route) => {
                let at = route.hits.min(route.replies.len() - 1);
                route.hits += 1;
                let (status, body) = route.replies[at].clone();
                reply(status, &body)
            }
            None => reply(404, &json!({"message": "no route in the test"})),
        }
    }
}

pub struct FixedJwt;

impl Jwt for FixedJwt {
    fn jwt(&self, _: &Repo) -> Result<Zeroizing<String>, HostError> {
        Ok(Zeroizing::new(FAKE_JWT.to_string()))
    }
}

pub fn repo() -> Repo {
    Repo::parse(SLUG).unwrap()
}

pub fn host(script: &Arc<Script>) -> GithubHost {
    GithubHost::new(script.clone(), Arc::new(FixedJwt))
}
