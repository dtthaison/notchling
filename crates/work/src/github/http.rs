pub use super::rate::header;
use super::rate::RateLimit;
use super::types::{Error, Etag};

pub const JSON: &str = "application/vnd.github+json";
pub const DIFF: &str = "application/vnd.github.diff";
pub const RAW: &str = "application/vnd.github.raw+json";

#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Request {
    pub path: String,
    pub query: Vec<(String, String)>,
    pub accept: &'static str,
    pub etag: Option<Etag>,
    pub keep: Option<usize>,
}

impl Request {
    pub fn new(path: String, accept: &'static str) -> Request {
        Request {
            path,
            query: Vec::new(),
            accept,
            etag: None,
            keep: None,
        }
    }

    pub fn keeping(mut self, bytes: usize) -> Request {
        self.keep = Some(bytes);
        self
    }

    pub fn query(mut self, key: &str, value: &str) -> Request {
        self.query.push((key.into(), value.into()));
        self
    }

    pub fn etag(mut self, etag: Option<&Etag>) -> Request {
        self.etag = etag.cloned();
        self
    }

    pub fn key(&self) -> String {
        if self.query.is_empty() {
            return self.path.clone();
        }
        let query: Vec<String> = self.query.iter().map(|(k, v)| format!("{k}={v}")).collect();
        format!("{}?{}", self.path, query.join("&"))
    }
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Response {
    pub status: u16,
    pub headers: Vec<(String, String)>,
    pub body: String,
}

impl Response {
    pub fn new(status: u16, headers: &[(&str, &str)], body: &str) -> Response {
        Response {
            status,
            headers: headers
                .iter()
                .map(|(k, v)| (k.to_ascii_lowercase(), v.to_string()))
                .collect(),
            body: body.into(),
        }
    }

    pub fn header(&self, name: &str) -> Option<&str> {
        header(&self.headers, name)
    }

    pub fn etag(&self) -> Option<Etag> {
        Etag::new(self.header("etag")?)
    }

    pub fn rate(&self) -> RateLimit {
        RateLimit::from_headers(&self.headers)
    }

    pub fn has_next(&self) -> bool {
        self.header("link")
            .is_some_and(|link| link.contains("rel=\"next\""))
    }

    pub fn last_page(&self) -> Option<u32> {
        let link = self.header("link")?;
        let part = link.split(',').find(|part| part.contains("rel=\"last\""))?;
        let url = part.split('>').next()?.trim().trim_start_matches('<');
        let query = url.split_once('?')?.1;
        query
            .split('&')
            .find_map(|pair| pair.strip_prefix("page="))
            .and_then(|n| n.parse().ok())
    }
}

pub const ISSUE_EDITS_QUERY: &str = "query($owner:String!,$name:String!,$number:Int!){repository(owner:$owner,name:$name){issue(number:$number){lastEditedAt userContentEdits(first:100){nodes{editedAt deletedAt}pageInfo{hasNextPage}}}}}";

#[derive(Clone, PartialEq, Eq, Debug)]
pub struct GraphQl {
    pub query: &'static str,
    pub owner: String,
    pub name: String,
    pub number: u64,
}

impl GraphQl {
    pub fn issue_edits(owner: &str, name: &str, number: u64) -> GraphQl {
        GraphQl {
            query: ISSUE_EDITS_QUERY,
            owner: owner.into(),
            name: name.into(),
            number,
        }
    }

    pub fn read_only(&self) -> bool {
        let lower = self.query.to_ascii_lowercase();
        matches!(
            self.query,
            ISSUE_EDITS_QUERY
                | super::issues::ISSUE_STATUS
                | super::issues::PLANNING_STATUSES
                | super::issues::PULL_CLOSING
        ) && lower.starts_with("query")
            && !lower.contains("mutation")
            && !lower.contains("subscription")
    }
}

pub trait Transport: Send + Sync {
    fn get(&self, request: &Request) -> Result<Response, Error>;
    fn graphql(&self, request: &GraphQl) -> Result<Response, Error>;
}

fn split_head(text: &str) -> (&str, &str) {
    let crlf = text.find("\r\n\r\n").map(|i| (i, 4));
    let lf = text.find("\n\n").map(|i| (i, 2));
    let found = match (crlf, lf) {
        (Some(a), Some(b)) => Some(if a.0 <= b.0 { a } else { b }),
        (a, b) => a.or(b),
    };
    match found {
        Some((i, n)) => (&text[..i], &text[i + n..]),
        None => (text, ""),
    }
}

pub fn parse_gh_output(text: &str) -> Option<Response> {
    let mut rest = text.trim_start_matches(['\r', '\n']);
    loop {
        let (head, body) = split_head(rest);
        let mut lines = head.lines();
        let status_line = lines.next()?;
        if !status_line.starts_with("HTTP/") {
            return None;
        }
        let status: u16 = status_line.split_whitespace().nth(1)?.parse().ok()?;
        if body.starts_with("HTTP/") {
            rest = body;
            continue;
        }
        let headers = lines
            .filter_map(|line| line.split_once(':'))
            .map(|(k, v)| (k.trim().to_ascii_lowercase(), v.trim().to_string()))
            .collect();
        return Some(Response {
            status,
            headers,
            body: body.to_string(),
        });
    }
}
