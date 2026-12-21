use super::{Backoff, Error, Untrusted};
use serde::Deserialize;
use serde_json::Value;

pub const ISSUE_STATUS: &str = "query($owner:String!,$name:String!,$number:Int!){repository(owner:$owner,name:$name){issue(number:$number){id state status{name category{key}}}}}";
pub const PLANNING_STATUSES: &str = "query($owner:String!,$name:String!,$number:Int!){repository(owner:$owner,name:$name){issue(number:$number){id state status{name category{key}}} planningStatuses(first:20){nodes{id name category{key}}}}}";

pub const PULL_CLOSING: &str = "query($owner:String!,$name:String!,$number:Int!){repository(owner:$owner,name:$name){pullRequest(number:$number){closingIssuesReferences(first:20){nodes{number repository{nameWithOwner}}}}}}";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Comment {
    pub id: u64,
    pub author: String,
    pub association: String,
    pub created_at: String,
    pub body: Untrusted,
}

#[derive(Deserialize)]
struct RawComment {
    id: u64,
    user: Option<User>,
    author_association: Option<String>,
    created_at: String,
    body: Option<String>,
}

#[derive(Deserialize)]
struct User {
    login: String,
}

pub(super) fn comments(body: &str) -> Result<Vec<Comment>, Error> {
    let rows: Vec<RawComment> =
        serde_json::from_str(body).map_err(|_| Error::Unreadable("issue comments"))?;
    Ok(rows
        .into_iter()
        .map(|r| Comment {
            id: r.id,
            author: r.user.map(|u| u.login).unwrap_or_default(),
            association: r.author_association.unwrap_or_default(),
            created_at: r.created_at,
            body: Untrusted::new(r.body.unwrap_or_default()),
        })
        .collect())
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IssueStatus {
    pub id: String,
    pub open: bool,
    pub name: Option<String>,
    pub category: Option<String>,
    pub statuses: Vec<PlanningStatus>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlanningStatus {
    pub id: String,
    pub name: String,
    pub category: String,
}

impl PlanningStatus {
    pub fn matches(&self, target: &str) -> bool {
        let expected: &[&str] = match target {
            "Duplicate" => &["duplicate"],
            "Not planned" => &["not_planned"],
            "Todo" => &["planned"],
            "In progress" | "In review" => &["in_progress", "started"],
            _ => return false,
        };
        self.name.eq_ignore_ascii_case(target) && expected.contains(&self.category.as_str())
    }
}

pub(super) fn status(body: &str) -> Result<IssueStatus, Error> {
    let bad = Error::Unreadable("issue status");
    let json: Value = serde_json::from_str(body).map_err(|_| bad.clone())?;
    if let Some(errors) = json["errors"].as_array().filter(|v| !v.is_empty()) {
        return Err(if errors.iter().any(|e| e["type"] == "RATE_LIMITED") {
            Error::RateLimited(Backoff::NONE)
        } else {
            bad
        });
    }
    let repo = &json["data"]["repository"];
    let issue = &repo["issue"];
    let mut statuses = Vec::new();
    if let Some(nodes) = repo["planningStatuses"]["nodes"].as_array() {
        for node in nodes.iter().take(20) {
            statuses.push(PlanningStatus {
                id: node["id"].as_str().ok_or_else(|| bad.clone())?.into(),
                name: node["name"].as_str().ok_or_else(|| bad.clone())?.into(),
                category: node["category"]["key"]
                    .as_str()
                    .ok_or_else(|| bad.clone())?
                    .into(),
            });
        }
    }
    Ok(IssueStatus {
        id: issue["id"].as_str().ok_or(bad)?.into(),
        open: issue["state"] == "OPEN",
        name: issue["status"]["name"].as_str().map(String::from),
        category: issue["status"]["category"]["key"]
            .as_str()
            .map(String::from),
        statuses,
    })
}

pub(super) fn closing(body: &str, repo: &str) -> Result<Vec<u64>, Error> {
    let bad = Error::Unreadable("closing references");
    let json: Value = serde_json::from_str(body).map_err(|_| bad.clone())?;
    if let Some(errors) = json["errors"].as_array().filter(|v| !v.is_empty()) {
        return Err(if errors.iter().any(|e| e["type"] == "RATE_LIMITED") {
            Error::RateLimited(Backoff::NONE)
        } else {
            bad
        });
    }
    let nodes = json["data"]["repository"]["pullRequest"]["closingIssuesReferences"]["nodes"]
        .as_array()
        .ok_or(bad)?;
    Ok(nodes
        .iter()
        .filter(|n| {
            n["repository"]["nameWithOwner"]
                .as_str()
                .is_some_and(|name| name.eq_ignore_ascii_case(repo))
        })
        .filter_map(|n| n["number"].as_u64().filter(|n| *n > 0))
        .collect())
}
