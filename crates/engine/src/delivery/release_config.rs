use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Release {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub repo: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub python: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub smoke_machine: Option<String>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub bundles: BTreeMap<String, String>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub checkouts: BTreeMap<String, String>,
    #[serde(flatten)]
    pub extra: BTreeMap<String, Value>,
}

impl Release {
    pub fn is_unset(&self) -> bool {
        self.repo.is_none()
            && self.python.is_none()
            && self.smoke_machine.is_none()
            && self.bundles.is_empty()
            && self.checkouts.is_empty()
            && self.extra.is_empty()
    }

    pub fn bundle_on(&self, machine: &str) -> Option<&str> {
        self.bundles.get(machine).map(String::as_str)
    }

    pub fn checkout_on(&self, machine: &str) -> Option<&str> {
        self.checkouts.get(machine).map(String::as_str)
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Floor {
    pub paths: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub test_sample: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub golden_sample: Option<String>,
    #[serde(flatten)]
    pub extra: BTreeMap<String, Value>,
}

impl Floor {
    pub fn is_unset(&self) -> bool {
        self.paths.is_empty()
            && self.test_sample.is_none()
            && self.golden_sample.is_none()
            && self.extra.is_empty()
    }
}

pub fn absolute_ok(text: &str) -> bool {
    (2..=300).contains(&text.chars().count())
        && text.starts_with('/')
        && !text.chars().any(|c| c.is_control() || c == '\\')
        && !text
            .split('/')
            .skip(1)
            .any(|p| p.is_empty() || p == "." || p == "..")
}

pub fn feed_ok(text: &str) -> bool {
    (9..=300).contains(&text.len())
        && text.starts_with("https://")
        && !text.chars().any(|c| c.is_control() || c.is_whitespace())
}

pub fn validate(
    feed: Option<&str>,
    release: &Release,
    floor: &Floor,
    machine_ok: impl Fn(&str) -> bool,
    path_ok: impl Fn(&str) -> bool,
) -> Result<(), (&'static str, &'static str)> {
    if feed.is_some_and(|f| !feed_ok(f)) {
        return Err(("releaseFeed", "must be an https:// address"));
    }
    if release.repo.as_deref().is_some_and(|r| !absolute_ok(r)) {
        return Err(("release.repo", "must be an absolute folder path"));
    }
    if release.python.as_deref().is_some_and(|p| !absolute_ok(p)) {
        return Err(("release.python", "must be an absolute path"));
    }
    if release
        .smoke_machine
        .as_deref()
        .is_some_and(|m| !machine_ok(m))
    {
        return Err(("release.smokeMachine", "is not a machine name"));
    }
    if release
        .bundles
        .iter()
        .chain(release.checkouts.iter())
        .any(|(m, p)| !machine_ok(m) || !absolute_ok(p))
    {
        return Err((
            "release.bundles",
            "maps a machine name to an absolute bundle path",
        ));
    }
    if floor.paths.len() > 50 || floor.paths.iter().any(|p| !path_ok(p)) {
        return Err(("floor.paths", "has an entry that is not a relative path"));
    }
    if [&floor.test_sample, &floor.golden_sample]
        .iter()
        .any(|s| s.as_deref().is_some_and(|p| !path_ok(p)))
    {
        return Err(("floor", "samples must be relative paths"));
    }
    Ok(())
}
