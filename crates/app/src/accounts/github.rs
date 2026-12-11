use notchling_engine::github::needs::Feature;
use notchling_engine::organizations::PERSONAL_ID;
use notchling_local_api::ops;
use notchling_locale as t;
use serde_json::{json, Value};

use crate::acting::Request;
use crate::inbox::consent_family::FamilyApply;

pub const CHOICES: [Feature; 5] = [
    Feature::Verifier,
    Feature::WorkStatus,
    Feature::Reviewer,
    Feature::MergeCards,
    Feature::Builder,
];

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Flow {
    pub org: String,
    pub action: String,
    pub features: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Org {
    pub id: String,
    pub name: String,
    pub github_owner: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Gap {
    pub feature: String,
    pub permission: String,
    pub access: String,
    pub grant_url: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Install {
    pub account: String,
    pub all_repos: bool,
    pub suspended: bool,
    pub missing: Vec<Gap>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Bot {
    pub app_id: String,
    pub login: Option<String>,
    pub owner: Option<String>,
    pub install_url: Option<String>,
    pub permissions_url: Option<String>,
    pub features: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Pending {
    Waiting,
    Done(String),
    Failed(String),
    Expired,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Page {
    pub org: String,
    pub bot: Option<Bot>,
    pub installs: Vec<Install>,
    pub pending: Option<Pending>,
}

fn text(v: &Value, key: &str) -> Option<String> {
    v.get(key)
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
}

pub fn flow_of(apply: &FamilyApply) -> Option<Flow> {
    (apply.op == ops::GITHUB_APP_FLOW).then(|| Flow {
        org: text(&apply.args, "org").unwrap_or_else(|| PERSONAL_ID.to_owned()),
        action: text(&apply.args, "action").unwrap_or_default(),
        features: text(&apply.args, "features"),
    })
}

fn gap(v: &Value) -> Option<Gap> {
    Some(Gap {
        feature: text(v, "feature")?,
        permission: text(v, "permission")?,
        access: text(v, "access")?,
        grant_url: text(v, "grantUrl"),
    })
}

fn install(v: &Value) -> Option<Install> {
    Some(Install {
        account: text(v, "account")?,
        all_repos: v.get("allRepos").and_then(Value::as_bool).unwrap_or(false),
        suspended: v.get("suspended").and_then(Value::as_bool).unwrap_or(false),
        missing: v
            .get("missing")
            .and_then(Value::as_array)
            .map(|l| l.iter().filter_map(gap).collect())
            .unwrap_or_default(),
    })
}

fn bot(v: &Value) -> Option<Bot> {
    Some(Bot {
        app_id: text(v, "appId")?,
        login: text(v, "login"),
        owner: text(v, "owner"),
        install_url: text(v, "installUrl"),
        permissions_url: text(v, "permissionsUrl"),
        features: v
            .get("features")
            .and_then(Value::as_array)
            .map(|l| {
                l.iter()
                    .filter_map(Value::as_str)
                    .map(str::to_owned)
                    .collect()
            })
            .unwrap_or_default(),
    })
}

fn pending(v: &Value) -> Option<Pending> {
    match v.get("state").and_then(Value::as_str)? {
        "waiting" => Some(Pending::Waiting),
        "done" => Some(Pending::Done(text(v, "login").unwrap_or_default())),
        "failed" => Some(Pending::Failed(text(v, "reason").unwrap_or_default())),
        "expired" => Some(Pending::Expired),
        _ => None,
    }
}

pub fn parse(v: &Value) -> Option<Page> {
    Some(Page {
        org: text(v, "org")?,
        bot: v.get("app").and_then(bot),
        installs: v
            .get("installations")
            .and_then(Value::as_array)
            .map(|l| l.iter().filter_map(install).collect())
            .unwrap_or_default(),
        pending: v.get("pending").and_then(pending),
    })
}

pub fn feature_word(id: &str) -> String {
    match Feature::parse(id) {
        Some(Feature::Core) => t::github::app_feature_core().to_owned(),
        Some(Feature::Verifier) => t::github::app_feature_verifier().to_owned(),
        Some(Feature::WorkStatus) => t::github::app_feature_work_status().to_owned(),
        Some(Feature::Reviewer) => t::github::app_feature_reviewer().to_owned(),
        Some(Feature::MergeCards) => t::github::app_feature_merge_cards().to_owned(),
        Some(Feature::Builder) => t::github::app_feature_builder().to_owned(),
        None => id.to_owned(),
    }
}

impl Install {
    pub fn line(&self) -> String {
        if self.suspended {
            t::github::app_suspended().to_owned()
        } else if self.missing.is_empty() {
            t::github::app_all_granted().to_owned()
        } else {
            t::github::app_missing_count(self.missing.len() as i64)
        }
    }

    pub fn gap_lines(&self) -> Vec<String> {
        self.missing
            .iter()
            .map(|g| {
                t::github::app_missing_title(
                    &feature_word(&g.feature),
                    &g.permission,
                    &g.access,
                    &self.account,
                )
            })
            .collect()
    }
}

impl Bot {
    pub fn title(&self) -> String {
        self.login
            .clone()
            .unwrap_or_else(|| t::github::app_linked_id(&self.app_id))
    }

    pub fn subtitle(&self) -> String {
        match &self.owner {
            Some(owner) => t::github::app_owned_by(owner),
            None => t::github::app_linked_id(&self.app_id),
        }
    }
}

impl Pending {
    pub fn line(&self) -> String {
        match self {
            Pending::Waiting => t::github::app_waiting().to_owned(),
            Pending::Done(login) => t::github::app_created(login),
            Pending::Failed(reason) => t::github::app_failed(reason),
            Pending::Expired => t::github::app_expired().to_owned(),
        }
    }
}

pub fn features_arg(picked: &[Feature]) -> String {
    picked.iter().map(|f| f.id()).collect::<Vec<_>>().join(",")
}

pub fn picked_from(list: Option<&str>) -> Vec<Feature> {
    match list {
        Some(list) => list
            .split(',')
            .filter_map(|s| Feature::parse(s.trim()))
            .collect(),
        None => notchling_engine::github::needs::STARTING.to_vec(),
    }
}

pub fn orgs(v: &Value) -> Vec<Org> {
    v.get("organizations")
        .and_then(Value::as_array)
        .map(|l| {
            l.iter()
                .filter_map(|o| {
                    Some(Org {
                        id: text(o, "id")?,
                        name: text(o, "name")?,
                        github_owner: text(o, "githubOwner"),
                    })
                })
                .collect()
        })
        .unwrap_or_default()
}

pub fn default_org(orgs: &[Org]) -> String {
    orgs.iter()
        .find(|o| o.id == PERSONAL_ID)
        .or_else(|| orgs.first())
        .map(|o| o.id.clone())
        .unwrap_or_else(|| PERSONAL_ID.to_owned())
}

pub fn list_orgs() -> Request {
    Request {
        op: ops::ORGANIZATIONS_LIST,
        args: json!({}),
    }
}

pub fn get(org: &str) -> Request {
    Request {
        op: ops::GITHUB_APP_GET,
        args: json!({"org": org}),
    }
}

pub fn check(org: &str) -> Request {
    Request {
        op: ops::GITHUB_APP_CHECK,
        args: json!({"org": org}),
    }
}

pub fn create(org: &str, owner: &str, organization: bool, picked: &[Feature]) -> Request {
    let mut args = json!({
        "org": org,
        "ownerKind": if organization { "organization" } else { "user" },
        "features": features_arg(picked),
    });
    if !owner.trim().is_empty() {
        args["owner"] = json!(owner.trim());
    }
    Request {
        op: ops::GITHUB_APP_CREATE,
        args,
    }
}

pub fn paste(org: &str, address: &str) -> Request {
    Request {
        op: ops::GITHUB_APP_CREATE_PASTE,
        args: json!({"org": org, "address": address.trim()}),
    }
}

pub fn link(org: &str, app_id: &str, key_entry: &str) -> Request {
    Request {
        op: ops::GITHUB_APP_LINK,
        args: json!({"org": org, "appId": app_id.trim(), "keyEntry": key_entry.trim()}),
    }
}

pub fn forget(org: &str, keep_key: bool) -> Request {
    Request {
        op: ops::GITHUB_APP_FORGET,
        args: json!({"org": org, "keepKey": keep_key}),
    }
}

pub fn start_url(reply: &Value) -> Option<String> {
    text(reply, "startUrl").filter(|u| u.starts_with("http://127.0.0.1:"))
}
