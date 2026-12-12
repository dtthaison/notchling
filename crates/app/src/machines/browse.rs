use std::collections::{BTreeMap, BTreeSet};

use notchling_engine::machines::morning::MorningKind;
use notchling_engine::machines::registry::{Machine, MachineOs};
use notchling_engine::machines::step::{CheckState, StepId};
use notchling_engine::versions::{Mark, ToolState};
use notchling_kit::Icon;
use notchling_locale::{cluster, machine as t};

use super::model::MachinesModel;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Filter {
    #[default]
    All,
    Online,
    Offline,
    NeedsAction,
    Updates,
    Tools,
    Joined,
    NotJoined,
    Jobs,
    Morning(MorningKind),
}

impl Filter {
    pub fn title(self) -> &'static str {
        match self {
            Self::All => t::browser_all(),
            Self::Online => cluster::online(),
            Self::Offline => cluster::offline(),
            Self::NeedsAction => t::browser_needs_action(),
            Self::Updates => t::browser_updates(),
            Self::Tools => t::browser_tool_updates(),
            Self::Joined => cluster::section_members(),
            Self::NotJoined => t::browser_not_joined(),
            Self::Jobs => t::browser_workers(),
            Self::Morning(MorningKind::Ready) => t::browser_ready(),
            Self::Morning(MorningKind::NeedsYou) => t::browser_needs_you(),
            Self::Morning(MorningKind::Stuck) => t::browser_stuck(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Reach {
    Online,
    Offline,
    Unknown,
    Pending,
}

impl Reach {
    fn of(state: Option<&CheckState>, enabled: bool) -> Self {
        match state {
            Some(CheckState::Pass(_)) => Self::Online,
            Some(CheckState::Fail(message))
                if enabled
                    && [
                        "timed out",
                        "No route to host",
                        "Network is unreachable",
                        "Connection refused",
                    ]
                    .iter()
                    .any(|reason| message.contains(reason)) =>
            {
                Self::Offline
            }
            None if enabled => Self::Pending,
            _ => Self::Unknown,
        }
    }

    fn label(self) -> (&'static str, Icon) {
        match self {
            Self::Online => (cluster::online(), Icon::Done),
            Self::Offline => (cluster::offline(), Icon::Fail),
            Self::Unknown => (t::browser_unknown(), Icon::Unsure),
            Self::Pending => (t::browser_pending(), Icon::Circle),
        }
    }
}

pub struct Row {
    pub id: String,
    pub title: String,
    pub subtitle: String,
    pub mark: Icon,
    pub flag: Option<Icon>,
}

struct Registered {
    row: Row,
    organization: String,
    reach: Reach,
    joined: bool,
    warning: bool,
    update: bool,
    tools: bool,
    search: Vec<String>,
    repos: Vec<String>,
}

fn matches(query: &str, fields: &[String]) -> bool {
    query.is_empty()
        || fields
            .iter()
            .any(|field| field.to_lowercase().contains(query))
}

impl Registered {
    fn new(model: &MachinesModel, machine: &Machine) -> Self {
        let m = model.engine().overlaid(machine);
        let results = model.engine().results(&m.name);
        let reach = Reach::of(
            results.get(&StepId::REACHABLE).map(|r| &r.state),
            model.can_act(),
        );
        let joined = results
            .get(&StepId::NODE_JOINED)
            .is_some_and(|r| r.state.is_pass());
        let warning = results.values().any(|r| r.state.is_fail()) && model.can_act()
            || model
                .outcomes
                .get(&m.name)
                .is_some_and(|line| !line.ok && !line.guidance);
        let update = model
            .update_banner
            .as_ref()
            .is_some_and(|u| u.names.contains(&m.name));
        let tools = model.version_rows(&m.name).is_some_and(|rows| {
            rows.iter()
                .any(|r| matches!(r.mark, Mark::Behind | Mark::Ahead | Mark::CantPin))
        });
        let os = match m.os {
            Some(MachineOs::MacOs) => cluster::os_macos(),
            Some(MachineOs::Linux) => cluster::os_linux(),
            None => t::browser_unknown(),
        };
        let role = if m.sd_worker().is_some() || joined {
            cluster::role_worker()
        } else if m.node.is_some() {
            t::browser_not_joined()
        } else {
            t::browser_registered()
        };
        let (state, mark) = reach.label();
        let organization = m.organization_id().to_owned();
        let mut search = vec![
            m.name.clone(),
            m.host.clone(),
            organization.clone(),
            os.into(),
            role.into(),
            state.into(),
        ];
        search.extend(m.addresses.iter().map(|address| address.host.clone()));
        if let Some(found) = results
            .get(&StepId::TOOL_VERSIONS)
            .and_then(|r| r.detected.tools.as_ref())
        {
            for (tool, state) in &found.tools {
                if matches!(state, ToolState::Installed { .. }) {
                    search.push(tool.title().into());
                }
            }
        }
        let repos = m
            .sd_worker()
            .into_iter()
            .flat_map(|j| &j.repos)
            .map(|r| r.github.clone())
            .collect();
        let mut fields = vec![role, os, state];
        if m.node.is_some() && !joined && role != t::browser_not_joined() {
            fields.push(t::browser_not_joined());
        }
        let flag = if model.engine().running(&m.name).is_some() {
            Some(Icon::Working)
        } else if update || tools {
            Some(Icon::ArrowUp)
        } else {
            warning.then_some(Icon::Warning)
        };
        Self {
            row: Row {
                id: m.name.clone(),
                title: m.name,
                subtitle: fields.join(" · "),
                mark,
                flag,
            },
            organization,
            reach,
            joined,
            warning,
            update,
            tools,
            search,
            repos,
        }
    }

    fn accepts(&self, filter: Filter) -> bool {
        match filter {
            Filter::All | Filter::Jobs => true,
            Filter::Online => self.reach == Reach::Online,
            Filter::Offline => self.reach == Reach::Offline,
            Filter::Joined => self.joined,
            Filter::NotJoined => !self.joined,
            Filter::NeedsAction => self.warning,
            Filter::Updates => self.update,
            Filter::Tools => self.tools,
            Filter::Morning(_) => false,
        }
    }
}

pub struct Browser {
    pub rows: Vec<Row>,
    pub organizations: BTreeMap<String, usize>,
    pub filters: Vec<(Filter, usize)>,
}

impl Browser {
    pub fn new(
        model: &MachinesModel,
        filter: Filter,
        org: Option<&str>,
        query: &str,
        reverse: bool,
    ) -> Self {
        let query = query.trim().to_lowercase();
        let mut organizations = BTreeMap::new();
        let mut machines = BTreeMap::new();
        for machine in &model.machines {
            let reg = Registered::new(model, machine);
            *organizations.entry(reg.organization.clone()).or_insert(0) += 1;
            if org.is_none_or(|o| reg.organization == o) {
                machines.insert(machine.name.as_str(), reg);
            }
        }
        let mut filters = [
            Filter::All,
            Filter::Online,
            Filter::Offline,
            Filter::NeedsAction,
            Filter::Updates,
            Filter::Tools,
            Filter::Joined,
            Filter::NotJoined,
            Filter::Jobs,
        ]
        .into_iter()
        .map(|f| (f, machines.values().filter(|r| r.accepts(f)).count()))
        .collect::<Vec<_>>();
        let mut rows = Vec::new();
        let mut jobs = BTreeSet::new();
        for kind in [
            MorningKind::Ready,
            MorningKind::NeedsYou,
            MorningKind::Stuck,
        ] {
            let mut count = 0;
            for item in model.items.iter().filter(|item| item.kind == kind) {
                let machine = machines.get(item.machine.as_str());
                if org.is_some() && machine.is_none() {
                    continue;
                }
                count += 1;
                let issue = t::browser_issue(&item.repo, &item.issue.to_string());
                if !matches(
                    &query,
                    &[issue.clone(), item.title.clone(), item.machine.clone()],
                ) && !machine.is_some_and(|m| matches(&query, &m.search))
                {
                    continue;
                }
                jobs.insert(item.machine.as_str());
                if filter == Filter::Morning(kind) {
                    rows.push(Row {
                        id: item.id.clone(),
                        title: issue,
                        subtitle: t::browser_name(&item.machine, &item.title),
                        mark: match kind {
                            MorningKind::Ready => Icon::Done,
                            MorningKind::NeedsYou => Icon::Question,
                            MorningKind::Stuck => Icon::Warning,
                        },
                        flag: None,
                    });
                }
            }
            filters.push((Filter::Morning(kind), count));
        }
        for (name, m) in machines {
            if m.accepts(filter)
                && (matches(&query, &m.search)
                    || filter == Filter::Jobs && (matches(&query, &m.repos) || jobs.contains(name)))
            {
                rows.push(m.row);
            }
        }
        rows.sort_by_cached_key(|r| (r.title.to_lowercase(), r.id.clone()));
        if reverse {
            rows.reverse();
        }
        Self {
            rows,
            organizations,
            filters,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::machines::renders::{model, Shown};
    use notchling_engine::machines::addresses::{AddressKind, MachineAddress};

    #[test]
    fn a_failed_refresh_is_not_proof_of_offline() {
        assert_eq!(Reach::of(None, true), Reach::Pending);
        assert_eq!(
            Reach::of(Some(&CheckState::Fail("no answer".into())), true),
            Reach::Unknown
        );
        assert_eq!(
            Reach::of(Some(&CheckState::CantTell("timed out".into())), true),
            Reach::Unknown
        );
        assert_eq!(
            Reach::of(Some(&CheckState::Fail("timed out".into())), true),
            Reach::Offline
        );
        assert!(
            Browser::new(&model(Shown::Machines), Filter::Offline, None, "", false)
                .rows
                .is_empty()
        );
    }

    #[test]
    fn only_safe_fields_and_installed_tools_are_searchable() {
        let mut model = model(Shown::Versions);
        let m = &mut model.machines[0];
        m.organization = Some("studio".into());
        m.addresses
            .push(MachineAddress::new(AddressKind::Lan, "another.test"));
        m.ssh_key = Some("excluded-identity".into());
        m.claude_secret = "excluded-usage".into();
        for text in ["studio", "ANOTHER", "codex", "m1"] {
            let page = Browser::new(&model, Filter::All, Some("studio"), text, false);
            assert_eq!(page.rows.len(), 1, "{text}");
            assert_eq!(page.rows[0].id, "m1");
        }
        for text in ["excluded", "antigravity"] {
            assert!(Browser::new(&model, Filter::All, None, text, false)
                .rows
                .is_empty());
        }
        assert!(!Browser::new(&model, Filter::Jobs, None, "me/app", false)
            .rows
            .is_empty());
    }
}
