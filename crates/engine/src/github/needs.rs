use serde_json::{json, Map, Value};
use std::collections::BTreeMap;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Feature {
    Core,
    Verifier,
    WorkStatus,
    Reviewer,
    MergeCards,
    Builder,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Access {
    Read,
    Write,
}

impl Access {
    pub fn name(self) -> &'static str {
        match self {
            Access::Read => "read",
            Access::Write => "write",
        }
    }

    pub fn parse(text: &str) -> Option<Access> {
        match text {
            "read" => Some(Access::Read),
            "write" | "admin" => Some(Access::Write),
            _ => None,
        }
    }
}

pub const METADATA: &str = "metadata";
pub const ISSUES: &str = "issues";
pub const CONTENTS: &str = "contents";
pub const PULL_REQUESTS: &str = "pull_requests";
pub const CHECKS: &str = "checks";

pub const FORBIDDEN: [&str; 6] = [
    "administration",
    "workflows",
    "secrets",
    "actions",
    "members",
    "organization_administration",
];

pub const ALL: [Feature; 6] = [
    Feature::Core,
    Feature::Verifier,
    Feature::WorkStatus,
    Feature::Reviewer,
    Feature::MergeCards,
    Feature::Builder,
];

pub const STARTING: [Feature; 3] = [Feature::Verifier, Feature::WorkStatus, Feature::Reviewer];

impl Feature {
    pub fn id(self) -> &'static str {
        match self {
            Feature::Core => "core",
            Feature::Verifier => "verifier",
            Feature::WorkStatus => "work_status",
            Feature::Reviewer => "reviewer",
            Feature::MergeCards => "merge_cards",
            Feature::Builder => "builder",
        }
    }

    pub fn parse(text: &str) -> Option<Feature> {
        ALL.into_iter().find(|f| f.id() == text.trim())
    }

    pub fn reads(self) -> &'static [&'static str] {
        match self {
            Feature::Core => &[METADATA],
            Feature::Verifier => &[ISSUES, CONTENTS],
            Feature::WorkStatus => &[CONTENTS, PULL_REQUESTS],
            Feature::Reviewer => &[PULL_REQUESTS, CONTENTS],
            Feature::MergeCards => &[PULL_REQUESTS, CHECKS],
            Feature::Builder => &[CONTENTS],
        }
    }

    pub fn writes(self) -> &'static [&'static str] {
        match self {
            Feature::Core | Feature::MergeCards => &[],
            Feature::Verifier | Feature::WorkStatus => &[ISSUES],
            Feature::Reviewer => &[PULL_REQUESTS],
            Feature::Builder => &[CONTENTS, PULL_REQUESTS],
        }
    }
}

pub fn parse_features(list: &str) -> Result<Vec<Feature>, String> {
    let mut out = Vec::new();
    for item in list.split(',').map(str::trim).filter(|s| !s.is_empty()) {
        let feature = Feature::parse(item).ok_or_else(|| format!("unknown feature {item}"))?;
        if !out.contains(&feature) {
            out.push(feature);
        }
    }
    Ok(out)
}

pub fn needed(features: &[Feature]) -> BTreeMap<&'static str, Access> {
    let mut out: BTreeMap<&'static str, Access> = BTreeMap::new();
    let all = std::iter::once(Feature::Core).chain(features.iter().copied());
    for feature in all {
        for name in feature.reads() {
            out.entry(name).or_insert(Access::Read);
        }
        for name in feature.writes() {
            out.insert(name, Access::Write);
        }
    }
    out
}

pub fn forbidden(name: &str, access: Access) -> bool {
    match name {
        "actions" => access == Access::Write,
        other => FORBIDDEN.contains(&other),
    }
}

pub fn extra_grants(permissions: &Value) -> Vec<String> {
    granted(permissions)
        .into_iter()
        .filter(|(name, access)| forbidden(name, *access))
        .map(|(name, _)| name)
        .collect()
}

pub fn granted(permissions: &Value) -> BTreeMap<String, Access> {
    permissions
        .as_object()
        .map(|map| {
            map.iter()
                .filter_map(|(k, v)| Some((k.clone(), Access::parse(v.as_str()?)?)))
                .collect()
        })
        .unwrap_or_default()
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Missing {
    pub feature: Feature,
    pub permission: &'static str,
    pub access: Access,
}

impl Missing {
    pub fn key(&self) -> String {
        format!("{}:{}", self.permission, self.access.name())
    }

    pub fn blocks_reads(&self) -> bool {
        self.access == Access::Read
    }
}

pub fn missing(granted: &BTreeMap<String, Access>, features: &[Feature]) -> Vec<Missing> {
    let mut out = Vec::new();
    let all = std::iter::once(Feature::Core)
        .chain(features.iter().copied().filter(|f| *f != Feature::Core));
    for feature in all {
        let wants = feature
            .reads()
            .iter()
            .map(|n| (*n, Access::Read))
            .chain(feature.writes().iter().map(|n| (*n, Access::Write)));
        for (permission, access) in wants {
            let has = granted.get(permission).copied();
            if has.is_none_or(|h| h < access) {
                let item = Missing {
                    feature,
                    permission,
                    access,
                };
                if !out.contains(&item) {
                    out.push(item);
                }
            }
        }
    }
    out
}

pub fn can_write(granted: &BTreeMap<String, Access>, feature: Feature) -> bool {
    missing(granted, &[feature])
        .iter()
        .all(|m| m.feature != feature)
}

pub fn can_read(granted: &BTreeMap<String, Access>, feature: Feature) -> bool {
    missing(granted, &[feature])
        .iter()
        .all(|m| !m.blocks_reads())
}

pub struct ManifestInput<'a> {
    pub name: &'a str,
    pub url: &'a str,
    pub redirect_url: &'a str,
    pub features: &'a [Feature],
}

pub fn manifest(input: &ManifestInput) -> Result<Value, String> {
    let name = input.name.trim();
    if name.is_empty() || name.chars().count() > 34 {
        return Err("the App name must be 1 to 34 characters".into());
    }
    if !input.redirect_url.starts_with("http://127.0.0.1:") {
        return Err("the redirect must be on 127.0.0.1".into());
    }
    if !input.url.starts_with("https://") {
        return Err("the homepage must be https".into());
    }
    let mut permissions = Map::new();
    for (name, access) in needed(input.features) {
        if forbidden(name, access) {
            return Err(format!("{name} is never asked for"));
        }
        permissions.insert(name.into(), json!(access.name()));
    }
    Ok(json!({
        "name": name,
        "url": input.url,
        "hook_attributes": {"url": input.url, "active": false},
        "redirect_url": input.redirect_url,
        "public": false,
        "default_permissions": Value::Object(permissions),
        "default_events": [],
    }))
}

pub fn checked(manifest: &Value) -> Result<(), String> {
    if manifest["hook_attributes"]["active"] != json!(false) {
        return Err("the webhook must be off".into());
    }
    if manifest["public"] != json!(false) {
        return Err("the App must be private".into());
    }
    let perms = manifest["default_permissions"]
        .as_object()
        .ok_or("no permissions")?;
    for (name, value) in perms {
        let access = value
            .as_str()
            .and_then(Access::parse)
            .ok_or_else(|| format!("{name} has no access"))?;
        if forbidden(name, access) {
            return Err(format!("{name} is never asked for"));
        }
    }
    Ok(())
}

#[cfg(test)]
#[path = "tests_needs.rs"]
mod tests;
