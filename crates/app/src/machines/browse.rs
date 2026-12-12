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

#[derive(Clone)]
pub struct Row {
    pub id: String,
    pub title: String,
    pub subtitle: String,
    pub mark: Icon,
    pub flag: Option<Icon>,
    order: (String, i64),
}

struct Registered {
    row: Row,
    organization: String,
    reach: Reach,
    joined: bool,
    not_joined: bool,
    job: bool,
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
        let join = results.get(&StepId::NODE_JOINED);
        let joined = join.is_some_and(|r| r.state.is_pass());
        let not_joined = m.node.is_some()
            && join.is_some_and(|r| {
                r.state.is_fail()
                    && (r.detected.node.is_some() || r.detected.other_cluster.is_some())
            });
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
        } else if not_joined {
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
        if not_joined && role != t::browser_not_joined() {
            fields.push(t::browser_not_joined());
        } else if m.node.is_some() && !not_joined && join.is_some_and(|r| r.state.is_fail()) {
            fields.push(t::browser_cluster_unknown());
        }
        let flag = if model.engine().running(&m.name).is_some() {
            Some(Icon::Working)
        } else if update || tools {
            Some(Icon::ArrowUp)
        } else {
            warning.then_some(Icon::Warning)
        };
        let job = m.sd_worker().is_some();
        Self {
            row: Row {
                id: m.name.clone(),
                order: (m.name.to_lowercase(), 0),
                title: m.name,
                subtitle: fields.join(" · "),
                mark,
                flag,
            },
            job,
            organization,
            reach,
            joined,
            not_joined,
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
            Filter::NotJoined => self.not_joined,
            Filter::NeedsAction => self.warning,
            Filter::Updates => self.update,
            Filter::Tools => self.tools,
            Filter::Morning(_) => false,
        }
    }

    fn counts(&self, filter: Filter) -> bool {
        match filter {
            Filter::Jobs => self.job,
            _ => self.accepts(filter),
        }
    }
}

pub struct Browser {
    pub rows: Vec<Row>,
    pub organizations: BTreeMap<String, usize>,
    pub filters: Vec<(Filter, usize)>,
    pub organization: Option<String>,
}

#[derive(Default)]
pub struct Registry {
    key: Option<(u64, u64, bool, Vec<Machine>)>,
    list: Vec<Registered>,
    pub builds: usize,
}

impl Registry {
    fn get(&mut self, model: &MachinesModel) -> &[Registered] {
        let key = (
            model.engine().revision(),
            model.changes(),
            model.can_act(),
            model.machines.clone(),
        );
        if self.key.as_ref() != Some(&key) {
            self.list = model
                .machines
                .iter()
                .map(|machine| Registered::new(model, machine))
                .collect();
            self.key = Some(key);
            self.builds += 1;
        }
        &self.list
    }
}

impl Browser {
    pub fn new(
        model: &MachinesModel,
        filter: Filter,
        org: Option<&str>,
        query: &str,
        reverse: bool,
    ) -> Self {
        Self::cached(&mut Registry::default(), model, filter, org, query, reverse)
    }

    pub fn cached(
        registry: &mut Registry,
        model: &MachinesModel,
        filter: Filter,
        org: Option<&str>,
        query: &str,
        reverse: bool,
    ) -> Self {
        let query = query.trim().to_lowercase();
        let registered = registry.get(model);
        let mut organizations = BTreeMap::new();
        for reg in registered {
            *organizations.entry(reg.organization.clone()).or_insert(0) += 1;
        }
        let org = org.filter(|o| organizations.contains_key(*o));
        let mut machines = BTreeMap::new();
        for reg in registered {
            if org.is_none_or(|o| reg.organization == o) {
                machines.insert(reg.row.id.as_str(), reg);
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
        .map(|f| (f, machines.values().filter(|r| r.counts(f)).count()))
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
                        order: (item.repo.to_lowercase(), item.issue),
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
                rows.push(m.row.clone());
            }
        }
        rows.sort_by(|x, y| x.order.cmp(&y.order).then_with(|| x.id.cmp(&y.id)));
        if reverse {
            rows.reverse();
        }
        Self {
            rows,
            organizations,
            filters,
            organization: org.map(str::to_owned),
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

    fn count(page: &Browser, filter: Filter) -> usize {
        page.filters.iter().find(|(f, _)| *f == filter).unwrap().1
    }

    #[test]
    fn not_joined_requires_an_answer_from_the_remote_service() {
        use notchling_engine::machines::registry::NodeSettings;
        use notchling_engine::machines::step::CheckResult;
        let mut model = model(Shown::Machines);
        for m in &mut model.machines {
            m.node = Some(NodeSettings::default());
        }
        let ids = |model: &MachinesModel| {
            Browser::new(model, Filter::NotJoined, None, "", false)
                .rows
                .into_iter()
                .map(|r| r.id)
                .collect::<Vec<_>>()
        };
        assert!(ids(&model).is_empty());
        model.engine().show(
            "m1",
            StepId::NODE_JOINED,
            CheckResult::fail("the Notchling service there didn't answer"),
        );
        assert!(ids(&model).is_empty());
        let page = Browser::new(&model, Filter::All, None, "", false);
        let row = page.rows.iter().find(|r| r.id == "m1").unwrap();
        assert!(!row.subtitle.contains(t::browser_not_joined()));
        assert!(row.subtitle.contains(t::browser_cluster_unknown()));
        let detected = notchling_engine::machines::step::Detected {
            node: Some("1234567890abcdef".into()),
            ..Default::default()
        };
        model.engine().show(
            "m1",
            StepId::NODE_JOINED,
            CheckResult::cant_tell("joining").detected(detected.clone()),
        );
        assert!(ids(&model).is_empty());
        model.engine().show(
            "m1",
            StepId::NODE_JOINED,
            CheckResult::fail("not in a cluster yet").detected(detected),
        );
        assert_eq!(ids(&model), ["m1"]);
        let page = Browser::new(&model, Filter::All, None, "", false);
        assert_eq!(count(&page, Filter::NotJoined), 1);
        let other = page.rows.iter().find(|r| r.id != "m1").unwrap();
        assert!(!other.subtitle.contains(t::browser_not_joined()));
        model.machines[0].node = None;
        assert!(ids(&model).is_empty());
    }

    #[test]
    fn issues_sort_by_number_and_worker_jobs_count_machines_with_a_job() {
        let mut model = model(Shown::Review);
        let mut ten = model.items[0].clone();
        ten.id = "ten".into();
        ten.issue = 10;
        let mut nine = ten.clone();
        nine.id = "nine".into();
        nine.issue = 9;
        model.items.extend([ten, nine]);
        let ids = |reverse| {
            Browser::new(
                &model,
                Filter::Morning(MorningKind::Ready),
                None,
                "",
                reverse,
            )
            .rows
            .into_iter()
            .map(|r| r.id)
            .collect::<Vec<_>>()
        };
        assert_eq!(ids(false), ["nine", "ten", "42"]);
        assert_eq!(ids(true), ["42", "ten", "nine"]);
        let page = Browser::new(&model, Filter::Jobs, None, "", false);
        let with_job = model
            .machines
            .iter()
            .filter(|m| m.sd_worker().is_some())
            .count();
        assert_eq!(count(&page, Filter::Jobs), with_job);
        assert_eq!(page.rows.len(), model.machines.len());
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

    #[test]
    fn a_gone_organization_stops_filtering_and_rows_are_built_once_per_change() {
        use notchling_engine::machines::step::CheckResult;
        let mut model = model(Shown::Machines);
        model.machines[0].organization = Some("studio".into());
        let mut registry = Registry::default();
        let page = Browser::cached(
            &mut registry,
            &model,
            Filter::All,
            Some("studio"),
            "",
            false,
        );
        assert_eq!(page.organization.as_deref(), Some("studio"));
        assert_eq!(page.rows.len(), 1);
        Browser::cached(&mut registry, &model, Filter::Online, None, "m", true);
        assert_eq!(registry.builds, 1);
        model.machines[0].organization = None;
        let page = Browser::cached(
            &mut registry,
            &model,
            Filter::All,
            Some("studio"),
            "",
            false,
        );
        assert_eq!(page.organization, None);
        assert_eq!(page.rows.len(), model.machines.len());
        assert_eq!(registry.builds, 2);
        model
            .engine()
            .show("m1", StepId::NODE_JOINED, CheckResult::fail("no"));
        Browser::cached(&mut registry, &model, Filter::All, None, "", false);
        assert_eq!(registry.builds, 3);
        model.set_update_banner(None);
        Browser::cached(&mut registry, &model, Filter::All, None, "", false);
        assert_eq!(registry.builds, 4);
    }
}
