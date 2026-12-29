use notchling_engine::sessions::Agent;
use notchling_locale as t;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use super::{AccountChoice, NewSession, Pick, Section};
use crate::accounts::codex_folder::FolderOwner;
use crate::accounts::menu::{Place, Target};
use crate::accounts::model::{ANTIGRAVITY, CODEX};
use crate::accounts::wire::{Provider, ProviderAccount};

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ToolLanes {
    pub supported: bool,
    pub opaque: BTreeMap<String, String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LaneOwners {
    pub place: Option<(PathBuf, PathBuf)>,
    pub organizations: BTreeMap<String, Option<String>>,
    pub folders: BTreeMap<String, FolderOwner>,
}

impl LaneOwners {
    pub(super) fn learn(&mut self, folder: &str) {
        let several = self.organizations.len() > 1;
        let Some((data_dir, home)) = self.place.as_ref().filter(|_| several) else {
            return;
        };
        let owner = FolderOwner::of(data_dir, home, folder);
        self.folders.insert(folder.to_owned(), owner);
    }

    fn refuses(&self, lane: &str, folder: &str) -> Option<&'static str> {
        let organization = self.organizations.get(lane)?;
        self.folders.get(folder)?.refuses(organization.as_deref())
    }
}

impl NewSession {
    pub fn with_lane_owners(mut self, owners: LaneOwners) -> NewSession {
        self.owners = owners;
        for folder in &self.folders {
            self.owners.learn(folder);
        }
        self
    }

    pub fn account_refused(&self, account: usize) -> Option<&'static str> {
        let Pick::Tool {
            lane: Some(lane), ..
        } = &self.accounts.get(account)?.pick
        else {
            return None;
        };
        self.owners.refuses(lane, self.folders.get(self.folder?)?)
    }
}

fn last_part(path: &str) -> &str {
    Path::new(path)
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or(path)
}

pub fn lane_for(
    lanes: &BTreeMap<String, ToolLanes>,
    provider: &str,
    account: &str,
    in_use: bool,
) -> Option<String> {
    if in_use {
        return None;
    }
    let tool = lanes.get(provider)?;
    if !tool.supported {
        return None;
    }
    tool.opaque.get(account).cloned()
}

pub fn accounts(
    targets: &[Target],
    agents: &[Agent],
    providers: &[Provider],
) -> Vec<AccountChoice> {
    accounts_with(targets, agents, providers, &BTreeMap::new())
}

pub fn accounts_with(
    targets: &[Target],
    agents: &[Agent],
    providers: &[Provider],
    lanes: &BTreeMap<String, ToolLanes>,
) -> Vec<AccountChoice> {
    let claude = |title: &str, detail: &str, pick: Pick| AccountChoice {
        title: title.to_owned(),
        detail: detail.to_owned(),
        section: Section::Claude,
        pick,
    };
    let mut list: Vec<AccountChoice> = targets
        .iter()
        .filter_map(|t| {
            Some(match &t.place {
                Place::Main => claude(&t.title, t::chat::sheet_main_login(), Pick::Claude(None)),
                Place::Lane(path) => claude(
                    &t.title,
                    t::chat::sheet_lane(),
                    Pick::Claude(Some(path.clone())),
                ),
                Place::Saved(account) => claude(
                    &t.title,
                    t::chat::sheet_opens_lane(),
                    Pick::ClaudeSaved(account.clone()),
                ),
                Place::Active | Place::Account(_) => return None,
            })
        })
        .collect();
    if list.is_empty() {
        list.push(claude(
            t::chat::tool_claude_code(),
            t::chat::sheet_main_login(),
            Pick::Claude(None),
        ));
        let claude_lanes: BTreeSet<&str> = agents
            .iter()
            .filter_map(|a| a.config_dir.as_deref())
            .collect();
        list.extend(claude_lanes.into_iter().map(|dir| {
            claude(
                last_part(dir),
                t::chat::sheet_lane(),
                Pick::Claude(Some(dir.to_owned())),
            )
        }));
    }
    for (id, section) in [(CODEX, Section::Codex), (ANTIGRAVITY, Section::Antigravity)] {
        let Some(p) = providers.iter().find(|p| p.id == id && p.available) else {
            continue;
        };
        let active = p.active_id.as_deref();
        let mut usable: Vec<&ProviderAccount> = p
            .accounts
            .iter()
            .filter(|acc| Some(acc.id.as_str()) == active || (acc.switchable && !acc.needs_login))
            .collect();
        usable.sort_by_key(|acc| Some(acc.id.as_str()) != active);
        let tool =
            |title: &str, detail: String, account: &str, switch: bool, lane: Option<String>| {
                AccountChoice {
                    title: title.to_owned(),
                    detail,
                    section,
                    pick: Pick::Tool {
                        provider: id.to_owned(),
                        account: account.to_owned(),
                        switch,
                        lane,
                    },
                }
            };
        for acc in &usable {
            let in_use = Some(acc.id.as_str()) == active;
            let lane = lane_for(lanes, id, &acc.id, in_use);
            let (detail, switch) = if in_use {
                (t::chat::sheet_in_use().to_owned(), false)
            } else if lane.is_some() {
                (t::chat::sheet_opens_lane().to_owned(), false)
            } else {
                (t::chat::sheet_switches(section.title()), true)
            };
            list.push(tool(&acc.email, detail, &acc.id, switch, lane));
        }
        if usable.is_empty() {
            if let Some(title) = &p.unlisted_active_title {
                list.push(tool(
                    title,
                    t::chat::sheet_in_use().to_owned(),
                    "",
                    false,
                    None,
                ));
            }
        }
    }
    list
}
