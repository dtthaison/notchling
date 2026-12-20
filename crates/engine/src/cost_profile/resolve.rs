use super::model::{Cell, Profile, Role, CLAUDE_EFFORTS, CLAUDE_FAMILIES};
use super::presets::data;
use crate::catalog::roles::Roles;
use crate::catalog::Tool;
use crate::catalog::{Catalog, LiveModel, Tier};
use crate::delegate::options::Tool as RunTool;
use crate::delegate::role_models::{self, Live};
use crate::tools::codex::models::Model as CodexModel;
use std::collections::BTreeMap;

const EFFORT_LADDER: [&str; 7] = [
    "low",
    "medium",
    "high",
    "xhigh",
    "max",
    "ultra",
    "persistent",
];

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Offer {
    pub id: String,
    pub efforts: Vec<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Available {
    pub claude: Option<BTreeMap<String, String>>,
    pub codex: Option<Vec<Offer>>,
    pub agy: Option<Vec<Offer>>,
    pub roles: Roles,
    pub codex_hints: Vec<(String, String)>,
    pub off: Vec<Tool>,
}

pub fn claude_family(id: &str) -> Option<&str> {
    let rest = id.strip_prefix("claude-")?;
    let family = rest.split('-').next()?;
    CLAUDE_FAMILIES.contains(&family).then_some(family)
}

impl Available {
    pub fn from_catalog(catalog: &Catalog, live: &[LiveModel]) -> Available {
        let mut newest: BTreeMap<String, String> = BTreeMap::new();
        let mut older: BTreeMap<String, String> = BTreeMap::new();
        for info in catalog.models(Tool::Claude, live) {
            let Some(family) = claude_family(&info.id).map(str::to_string) else {
                continue;
            };
            let slot = if info.tier == Tier::Current {
                &mut newest
            } else {
                &mut older
            };
            slot.entry(family).or_insert(info.id);
        }
        for (family, id) in older {
            newest.entry(family).or_insert(id);
        }
        Available {
            claude: Some(newest),
            codex: None,
            agy: None,
            roles: Roles::built_in(),
            codex_hints: Vec::new(),
            off: Vec::new(),
        }
    }

    pub fn with_off(mut self, off: Vec<Tool>) -> Available {
        self.off = off;
        self
    }

    pub fn with_roles(mut self, roles: Roles) -> Available {
        self.roles = roles;
        self
    }

    pub fn with_codex_hints(mut self, hints: Vec<(String, String)>) -> Available {
        self.codex_hints = hints;
        self
    }

    pub fn with_codex(mut self, models: &[CodexModel]) -> Available {
        if !models.is_empty() {
            self.codex = Some(
                models
                    .iter()
                    .map(|m| Offer {
                        id: m.slug.clone(),
                        efforts: m.efforts.clone(),
                    })
                    .collect(),
            );
        }
        self
    }

    pub fn with_agy(mut self, listed: &[(String, Vec<String>)]) -> Available {
        if !listed.is_empty() {
            self.agy = Some(
                listed
                    .iter()
                    .map(|(id, efforts)| Offer {
                        id: id.clone(),
                        efforts: efforts.clone(),
                    })
                    .collect(),
            );
        }
        self
    }

    pub fn claude_id(&self, family: &str) -> Option<&str> {
        self.claude.as_ref()?.get(family).map(String::as_str)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Note {
    pub code: &'static str,
    pub detail: String,
}

fn note(code: &'static str, detail: impl Into<String>) -> Note {
    Note {
        code,
        detail: detail.into(),
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Resolved {
    pub model: Option<String>,
    pub effort: String,
    pub notes: Vec<Note>,
    pub own: bool,
}

impl Resolved {
    pub fn text(&self) -> String {
        format!("{} {}", self.model.as_deref().unwrap_or("-"), self.effort)
    }
}

fn family_rank(family: &str) -> usize {
    CLAUDE_FAMILIES
        .iter()
        .position(|f| *f == family)
        .unwrap_or(0)
}

fn effort_rank(effort: &str) -> usize {
    CLAUDE_EFFORTS
        .iter()
        .position(|f| *f == effort)
        .unwrap_or(0)
}

fn claude_cell(role: Role, cell: &Cell, avail: &Available) -> Resolved {
    let mut model = cell.model.clone().unwrap_or_default();
    let mut effort = cell.effort.clone();
    let mut notes = Vec::new();
    if let Some(have) = &avail.claude {
        if !have.contains_key(&model) {
            let want = family_rank(&model);
            let pick = CLAUDE_FAMILIES
                .iter()
                .enumerate()
                .filter(|(_, f)| have.contains_key(**f))
                .min_by_key(|(i, _)| (*i < want, i.abs_diff(want)))
                .map(|(_, f)| f.to_string());
            if let Some(to) = pick {
                notes.push(note("model-missing", format!("{model} -> {to}")));
                model = to;
            }
        }
    }
    if let Some(floor) = data().floors.get(&role) {
        let below = family_rank(&model) < family_rank(&floor.model)
            || (model == floor.model && effort_rank(&effort) < effort_rank(&floor.effort));
        if below {
            notes.push(note(
                "floor",
                format!("{model} {effort} -> {} {}", floor.model, floor.effort),
            ));
            model = floor.model.clone();
            effort = floor.effort.clone();
        }
    }
    Resolved {
        model: Some(model),
        effort,
        notes,
        own: false,
    }
}

fn effort_level(effort: &str) -> usize {
    EFFORT_LADDER.iter().position(|e| *e == effort).unwrap_or(0)
}

pub(crate) fn supported_effort<'a>(effort: &'a str, offered: &'a [String]) -> Option<&'a str> {
    if offered.is_empty() || offered.iter().any(|e| e == effort) {
        return Some(effort);
    }
    let want = effort_level(effort);
    offered
        .iter()
        .filter(|e| effort_level(e) < want)
        .max_by_key(|e| effort_level(e))
        .map(String::as_str)
}

pub(crate) fn lowest_effort(offered: &[String]) -> Option<&str> {
    offered
        .iter()
        .min_by_key(|e| effort_level(e))
        .map(String::as_str)
}

fn view_role(role: Role) -> &'static str {
    match role {
        Role::Judge | Role::Hardest => "review-final",
        other => other.name(),
    }
}

fn offered_level(offer: &Offer, level: &str) -> String {
    supported_effort(level, &offer.efforts)
        .or_else(|| lowest_effort(&offer.efforts))
        .unwrap_or(level)
        .to_string()
}

fn other_cell(role: Role, tool: Tool, cell: &Cell, avail: &Available) -> Resolved {
    let (offers, run_tool, roles_name, hints) = if tool == Tool::Codex {
        (
            &avail.codex,
            RunTool::Codex,
            "codex",
            avail.codex_hints.clone(),
        )
    } else {
        (&avail.agy, RunTool::Agy, "antigravity", Vec::new())
    };
    let mut notes = Vec::new();
    let mut model = cell.model.clone();
    let mut effort = cell.effort.clone();
    let Some(offers) = offers else {
        return Resolved {
            model,
            effort,
            notes: vec![note("unchecked", "")],
            own: false,
        };
    };
    if let Some(want) = model.clone() {
        let live = Live {
            models: offers.iter().map(|o| o.id.clone()).collect(),
            hints,
            efforts: offers
                .iter()
                .map(|o| (o.id.clone(), o.efforts.clone()))
                .collect(),
        };
        let (to, level, _) = role_models::resolve(
            run_tool,
            &want,
            &effort,
            view_role(role),
            avail.roles.tool(roles_name),
            &live,
        );
        match to {
            Some(to) => {
                let level = match offers.iter().find(|o| o.id == to) {
                    Some(offer) if tool != Tool::Codex => offered_level(offer, &level),
                    _ => level,
                };
                if to != want {
                    notes.push(note("model-missing", format!("{want} -> {to}")));
                }
                if level != effort {
                    notes.push(note("effort-clamped", format!("{effort} -> {level}")));
                }
                model = Some(to);
                effort = level;
            }
            None => {
                let kept = offers.iter().find(|o| o.id == want).and_then(|offer| {
                    let level = offered_level(offer, &effort);
                    let roles = avail.roles.tool(roles_name);
                    (!roles.excluded(&want, &level, view_role(role))).then_some(level)
                });
                match kept {
                    Some(level) => {
                        if level != effort {
                            notes.push(note("effort-clamped", format!("{effort} -> {level}")));
                            effort = level;
                        }
                    }
                    None => notes.push(note("model-missing", want)),
                }
            }
        }
    }
    Resolved {
        model,
        effort,
        notes,
        own: false,
    }
}

pub fn resolve(profile: &Profile, role: Role, tool: Tool, avail: &Available) -> Option<Resolved> {
    if !profile.is_on(tool) {
        return None;
    }
    let own = profile.picks.contains_key(&(role, tool));
    let cell = profile.cell(role, tool)?;
    let mut resolved = match tool {
        Tool::Claude => claude_cell(role, &cell, avail),
        Tool::Codex | Tool::Antigravity => other_cell(role, tool, &cell, avail),
        Tool::Notchling => return None,
    };
    resolved.own = own;
    Some(resolved)
}

pub fn claude_ids(avail: &Available) -> BTreeMap<String, String> {
    avail.claude.clone().unwrap_or_default()
}
