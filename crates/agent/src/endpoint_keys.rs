use crate::cli::{fill_defaults, parse, resolve_home, Args, Command, Deps};
use crate::endpoint::Endpoint;
use crate::endpoint_open::variable;
use crate::endpoints::{Registry, FILE};
use crate::mcp::vault::Vault;
use crate::permission::Mode;
use crate::secrets::Env;
use notchling_engine::vault::entry::default_vars;
use notchling_engine::vault::{Kind, VaultEntry};
use serde::{Deserialize, Serialize};
use std::path::Path;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct KeyAt {
    pub entry: String,
    pub var: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Needs {
    pub endpoint: String,
    pub keys: Vec<KeyAt>,
    pub spare: Option<String>,
    pub terminal: bool,
    pub unsandboxed: bool,
    pub timeout: Option<u64>,
}

pub fn needs(args: &[String], deps: &Deps, location: Option<(&Path, &Path)>) -> Option<Needs> {
    let vault = deps.vault.as_deref()?;
    let env = deps.env.as_ref();
    let mut a = parse(args).ok()?;
    if !matches!(a.command, Command::Prompt | Command::Probe) {
        return None;
    }
    let home = resolve_home(&a, env, &deps.default_home);
    if let Ok(Some(info)) = crate::cli_run::resumed(&a, &home) {
        crate::cli_run::take_up(&mut a, &info);
    }
    fill_defaults(&mut a, location).ok()?;
    let refused_anyway = (a.endpoint.is_some() && a.base_url.is_some())
        || (a.trust && crate::cli_run::in_session(env))
        || a.folder.as_ref().is_some_and(|folder| !folder.is_dir());
    if refused_anyway {
        return None;
    }
    let model = a.model.clone()?;
    let data = location.map(|(data, _)| data);
    let own = match &a.endpoint {
        Some(name) => key_at(name, (data, a.allow_http), vault, env).ok()?,
        None => None,
    };
    let terminal = a.command == Command::Prompt && a.prompt.is_none();
    let reviewer = reviewer_of(&a, &home, location, &model).filter(|_| !terminal);
    let other = reviewer.as_ref().and_then(|(name, by_role)| {
        let at = (data, a.allow_http);
        let found = key_at(name, at, vault, env).ok().flatten()?;
        (!by_role || !found.asks).then_some(found)
    });
    let other = other.filter(|o| own.iter().all(|k| !same(&k.key.entry, &o.key.entry)));
    let endpoint = match (&own, &reviewer) {
        (None, Some((name, _))) => name.clone(),
        _ => a.endpoint.clone().unwrap_or_default(),
    };
    let by_role = reviewer.is_some_and(|(_, by_role)| by_role);
    let spare = other.as_ref().filter(|_| by_role);
    let spare = spare.map(|found| found.key.entry.clone());
    let keys: Vec<KeyAt> = own
        .into_iter()
        .chain(other)
        .map(|found| found.key)
        .collect();
    if keys.is_empty() {
        return None;
    }
    Some(Needs {
        endpoint,
        keys,
        spare,
        terminal,
        unsandboxed: a.mode.bounds() == Mode::Full && a.no_sandbox && !terminal,
        timeout: a.prompt.as_ref().map(|_| a.timeout),
    })
}

impl Needs {
    pub fn only_spare(&self) -> bool {
        let spare = |key: &KeyAt| self.spare.as_ref().is_some_and(|s| same(s, &key.entry));
        self.keys.iter().all(spare)
    }

    pub fn without_spare(mut self) -> Needs {
        if let Some(entry) = self.spare.take() {
            self.keys.retain(|key| !same(&key.entry, &entry));
        }
        self
    }
}

struct Found {
    key: KeyAt,
    asks: bool,
}

pub fn same(a: &str, b: &str) -> bool {
    a.to_lowercase() == b.to_lowercase()
}

fn reviewer_of(
    a: &Args,
    home: &Path,
    location: Option<(&Path, &Path)>,
    model: &str,
) -> Option<(String, bool)> {
    if a.command != Command::Prompt || a.mode != Mode::Auto {
        return None;
    }
    let chosen = crate::auto_reviewer::chosen(a, home, location, model).ok()?;
    let name = chosen.endpoint.filter(|name| !name.contains("://"))?;
    Some((name, chosen.from_role.is_some()))
}

fn key_at(
    name: &str,
    (data, allow_http): (Option<&Path>, bool),
    vault: &dyn Vault,
    env: &dyn Env,
) -> Result<Option<Found>, String> {
    let since = std::time::UNIX_EPOCH.elapsed().unwrap_or_default();
    let now = i64::try_from(since.as_secs()).unwrap_or(i64::MAX);
    let found = |item: VaultEntry, url: Option<String>| Found {
        asks: item.asks_at(now),
        key: KeyAt {
            var: variable(&item),
            entry: item.name,
            url,
        },
    };
    let find = |entry: &str| -> Result<Option<VaultEntry>, String> {
        let found = vault.entries(&[entry.to_string()])?;
        Ok(found.into_iter().find(|e| same(&e.name, entry)))
    };
    let registry = match data {
        Some(data) => Registry::load(&data.join(FILE))?,
        None => Registry::default(),
    };
    if let Some(row) = registry.get(name) {
        let Some(entry) = &row.entry else {
            return Ok(None);
        };
        let item = find(entry)?.ok_or("gone")?;
        return Ok(Some(found(item, None)));
    }
    let given = default_vars(name, Kind::Token).1;
    if env.get(&given).is_some_and(|value| !value.is_empty()) {
        return Ok(None);
    }
    let Some(item) = find(name)? else {
        return Ok(None);
    };
    let Some(url) = item.url.clone().filter(|url| !url.trim().is_empty()) else {
        return Ok(None);
    };
    Endpoint::check_url(name, &url, allow_http)?;
    Ok(Some(found(item, Some(url))))
}

#[cfg(test)]
#[path = "endpoint_keys_tests.rs"]
mod tests;
