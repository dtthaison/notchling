use super::rate::{Backoff, RateLimit};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::fmt;

#[derive(Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Repo {
    owner: String,
    name: String,
}

impl Repo {
    pub fn parse(text: &str) -> Result<Repo, Error> {
        let Some((owner, name)) = text.split_once('/') else {
            return Err(Error::Invalid("repository must be owner/name"));
        };
        let owner_ok = (1..=39).contains(&owner.len())
            && !owner.starts_with('-')
            && owner.chars().all(|c| c.is_ascii_alphanumeric() || c == '-');
        let name_ok = (1..=100).contains(&name.len())
            && name != "."
            && name != ".."
            && name
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'));
        if !owner_ok || !name_ok {
            return Err(Error::Invalid("repository must be owner/name"));
        }
        Ok(Repo {
            owner: owner.into(),
            name: name.into(),
        })
    }

    pub fn owner(&self) -> &str {
        &self.owner
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn full(&self) -> String {
        format!("{}/{}", self.owner, self.name)
    }

    pub fn path(&self, rest: &str) -> String {
        format!("repos/{}/{}/{rest}", self.owner, self.name)
    }
}

impl fmt::Debug for Repo {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}/{}", self.owner, self.name)
    }
}

impl fmt::Display for Repo {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}/{}", self.owner, self.name)
    }
}

#[derive(Clone, PartialEq, Eq, Hash, Debug, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Etag(String);

impl Etag {
    pub fn new(text: &str) -> Option<Etag> {
        let ok =
            (1..=200).contains(&text.len()) && text.bytes().all(|b| (0x20..=0x7e).contains(&b));
        ok.then(|| Etag(text.into()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

#[derive(Clone, PartialEq, Eq)]
pub struct Untrusted(String);

impl Untrusted {
    pub fn new(text: String) -> Untrusted {
        Untrusted(text)
    }

    pub fn expose(&self) -> &str {
        &self.0
    }

    pub fn len(&self) -> usize {
        self.0.len()
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

impl fmt::Debug for Untrusted {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Untrusted({} bytes)", self.0.len())
    }
}

pub fn hash_text(text: &str) -> String {
    Sha256::digest(text.as_bytes())
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Error {
    Invalid(&'static str),
    NotFound,
    Forbidden,
    RateLimited(Backoff),
    Server(u16),
    Status(u16),
    Timeout,
    Unavailable(&'static str),
    Unreadable(&'static str),
    Refused(&'static str),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Invalid(why) => write!(f, "invalid request: {why}"),
            Error::NotFound => write!(f, "GitHub says not found"),
            Error::Forbidden => write!(f, "GitHub refused access"),
            Error::RateLimited(_) => write!(f, "GitHub rate limit"),
            Error::Server(code) => write!(f, "GitHub server error {code}"),
            Error::Status(code) => write!(f, "GitHub answered {code}"),
            Error::Timeout => write!(f, "gh timed out"),
            Error::Unavailable(why) => write!(f, "gh unavailable: {why}"),
            Error::Unreadable(why) => write!(f, "GitHub reply unreadable: {why}"),
            Error::Refused(why) => write!(f, "{why}"),
        }
    }
}

impl std::error::Error for Error {}

#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Page<T> {
    NotModified {
        rate: RateLimit,
    },
    Fresh {
        value: T,
        etag: Option<Etag>,
        more: bool,
        rate: RateLimit,
    },
}

impl<T> Page<T> {
    pub fn rate(&self) -> &RateLimit {
        match self {
            Page::NotModified { rate } | Page::Fresh { rate, .. } => rate,
        }
    }

    pub fn fresh(self) -> Option<T> {
        match self {
            Page::Fresh { value, .. } => Some(value),
            Page::NotModified { .. } => None,
        }
    }

    pub fn etag(&self) -> Option<&Etag> {
        match self {
            Page::Fresh { etag, .. } => etag.as_ref(),
            Page::NotModified { .. } => None,
        }
    }

    pub fn is_not_modified(&self) -> bool {
        matches!(self, Page::NotModified { .. })
    }
}
