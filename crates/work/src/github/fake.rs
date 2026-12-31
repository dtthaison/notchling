use super::api::Api;
use super::http::{GraphQl, Request, Response, Transport, DIFF};
use super::types::Error;
use std::collections::{BTreeMap, VecDeque};
use std::sync::Mutex;

pub const NOW: u64 = 1_700_000_000;
pub const GRAPHQL: &str = "graphql";
pub const DIFF_ROUTE: &str = "@diff";
pub const STATUS_ROUTE: &str = "@status";

#[derive(Clone)]
enum Reply {
    Response(Response),
    Fail(Error),
}

#[derive(Default)]
pub struct FakeTransport {
    routes: Mutex<BTreeMap<String, VecDeque<Reply>>>,
    seen: Mutex<Vec<Request>>,
    seen_graphql: Mutex<Vec<GraphQl>>,
}

pub type FakeGitHub = Api<FakeTransport>;

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

impl FakeTransport {
    pub fn new() -> FakeTransport {
        FakeTransport::default()
    }

    fn push(&self, route: &str, reply: Reply) -> &Self {
        lock(&self.routes)
            .entry(route.into())
            .or_default()
            .push_back(reply);
        self
    }

    pub fn ok(&self, route: &str, body: &str, etag: Option<&str>) -> &Self {
        let mut headers = vec![
            ("x-ratelimit-remaining", "4990"),
            ("x-ratelimit-reset", "1700003600"),
        ];
        if let Some(etag) = etag {
            headers.push(("etag", etag));
        }
        self.push(route, Reply::Response(Response::new(200, &headers, body)))
    }

    pub fn respond(&self, route: &str, response: Response) -> &Self {
        self.push(route, Reply::Response(response))
    }

    pub fn status(&self, route: &str, status: u16, headers: &[(&str, &str)]) -> &Self {
        self.push(route, Reply::Response(Response::new(status, headers, "{}")))
    }

    pub fn fail(&self, route: &str, error: Error) -> &Self {
        self.push(route, Reply::Fail(error))
    }

    pub fn requests(&self) -> Vec<Request> {
        lock(&self.seen).clone()
    }

    pub fn graphql_requests(&self) -> Vec<GraphQl> {
        lock(&self.seen_graphql).clone()
    }

    fn next(&self, key: &str) -> Option<Reply> {
        let mut routes = lock(&self.routes);
        let route = routes
            .keys()
            .filter(|r| key.starts_with(r.as_str()))
            .max_by_key(|r| r.len())
            .cloned()?;
        let queue = routes.get_mut(&route)?;
        if queue.len() > 1 {
            queue.pop_front()
        } else {
            queue.front().cloned()
        }
    }
}

impl Transport for FakeTransport {
    fn graphql(&self, request: &GraphQl) -> Result<Response, Error> {
        lock(&self.seen_graphql).push(request.clone());
        match self.next(GRAPHQL) {
            None => Err(Error::Unavailable("no fake route")),
            Some(Reply::Fail(error)) => Err(error),
            Some(Reply::Response(response)) => Ok(response),
        }
    }

    fn get(&self, request: &Request) -> Result<Response, Error> {
        lock(&self.seen).push(request.clone());
        let key = request.key();
        let diff_key = format!("{key}{DIFF_ROUTE}");
        let own = request.accept == DIFF && lock(&self.routes).contains_key(&diff_key);
        let status =
            request.path.ends_with("/status") && lock(&self.routes).contains_key(STATUS_ROUTE);
        let key = match (own, status) {
            (true, _) => diff_key.as_str(),
            (_, true) => STATUS_ROUTE,
            _ => key.as_str(),
        };
        match self.next(key) {
            None => Err(Error::Unavailable("no fake route")),
            Some(Reply::Fail(error)) => Err(error),
            Some(Reply::Response(response)) => {
                let same = response.status == 200
                    && request
                        .etag
                        .as_ref()
                        .is_some_and(|sent| response.etag().as_ref() == Some(sent));
                if same {
                    let mut headers = response.headers.clone();
                    headers.retain(|(k, _)| k.starts_with("x-ratelimit") || k == "etag");
                    return Ok(Response {
                        status: 304,
                        headers,
                        body: String::new(),
                    });
                }
                Ok(response)
            }
        }
    }
}

impl FakeGitHub {
    pub fn fake() -> FakeGitHub {
        Api::new(FakeTransport::new()).with_clock(|| NOW)
    }
}
