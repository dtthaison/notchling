use super::types::{Error, Repo};
use super::write::{WriteResponse, WriteTransport};
use super::Backoff;
use serde_json::{json, Value};
use zeroize::Zeroizing;

pub const PAGE: usize = 100;
pub const PAGES: usize = 5;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Reachable {
    pub repo: Repo,
    pub private: bool,
    pub archived: bool,
    pub default_branch: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Listing {
    pub repos: Vec<Reachable>,
    pub truncated: bool,
}

fn status(response: &WriteResponse) -> Result<(), Error> {
    match response.status {
        200..=299 => Ok(()),
        404 | 410 => Err(Error::NotFound),
        429 => Err(Error::RateLimited(Backoff::NONE)),
        403 if String::from_utf8_lossy(&response.body)
            .to_lowercase()
            .contains("rate limit") =>
        {
            Err(Error::RateLimited(Backoff::NONE))
        }
        other => Err(Error::Status(other)),
    }
}

fn token_for(
    transport: &dyn WriteTransport,
    jwt: &str,
    installation: u64,
) -> Result<Zeroizing<String>, Error> {
    let body = json!({"permissions": {"metadata": "read"}});
    let response = transport.send(
        "POST",
        &format!("/app/installations/{installation}/access_tokens"),
        Some(&body),
        jwt,
    )?;
    status(&response)?;
    let mut value: Value = serde_json::from_slice(&response.body)
        .map_err(|_| Error::Unreadable("installation token"))?;
    let text = match value["token"].take() {
        Value::String(text) => Zeroizing::new(text),
        _ => return Err(Error::Unreadable("installation token")),
    };
    if !(1..=4096).contains(&text.len())
        || !text.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
    {
        return Err(Error::Unreadable("installation token"));
    }
    Ok(text)
}

fn row(item: &Value) -> Option<Reachable> {
    let full = item["full_name"].as_str()?;
    let repo = Repo::parse(full).ok()?;
    Some(Reachable {
        repo,
        private: item["private"].as_bool().unwrap_or(false),
        archived: item["archived"].as_bool().unwrap_or(false),
        default_branch: item["default_branch"]
            .as_str()
            .filter(|b| !b.is_empty() && b.len() <= 255)
            .map(str::to_owned),
    })
}

pub fn list(
    transport: &dyn WriteTransport,
    jwt: &str,
    installation: u64,
) -> Result<Listing, Error> {
    let token = token_for(transport, jwt, installation)?;
    let mut out = Listing::default();
    for page in 1..=PAGES + 1 {
        let path = format!("/installation/repositories?per_page={PAGE}&page={page}");
        let response = transport.send("GET", &path, None, &token)?;
        status(&response)?;
        let value: Value = serde_json::from_slice(&response.body)
            .map_err(|_| Error::Unreadable("GitHub App repositories"))?;
        let items = value["repositories"]
            .as_array()
            .ok_or(Error::Unreadable("GitHub App repositories"))?;
        if page > PAGES {
            out.truncated = !items.is_empty();
            break;
        }
        out.repos.extend(items.iter().filter_map(row));
        if items.len() < PAGE {
            break;
        }
    }
    out.repos.sort_by(|a, b| a.repo.cmp(&b.repo));
    Ok(out)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Found {
    pub installation: u64,
    pub account: String,
    pub suspended: bool,
    pub all_repos: bool,
}

pub fn installation_of(
    transport: &dyn WriteTransport,
    jwt: &str,
    repo: &Repo,
) -> Result<Option<Found>, Error> {
    let path = format!("/repos/{}/{}/installation", repo.owner(), repo.name());
    let response = transport.send("GET", &path, None, jwt)?;
    if response.status == 404 {
        return Ok(None);
    }
    status(&response)?;
    let value: Value = serde_json::from_slice(&response.body)
        .map_err(|_| Error::Unreadable("GitHub App installation"))?;
    let installation = value["id"]
        .as_u64()
        .filter(|id| *id != 0)
        .ok_or(Error::Unreadable("GitHub App installation"))?;
    let account = value["account"]["login"]
        .as_str()
        .ok_or(Error::Unreadable("GitHub App installation"))?
        .to_string();
    Ok(Some(Found {
        installation,
        account,
        suspended: !value["suspended_at"].is_null(),
        all_repos: value["repository_selection"].as_str() == Some("all"),
    }))
}

pub fn reaches(listing: &Listing, repo: &Repo) -> bool {
    listing
        .repos
        .iter()
        .any(|r| r.repo.full().eq_ignore_ascii_case(&repo.full()))
}

#[cfg(test)]
#[path = "tests_repos.rs"]
mod tests;
