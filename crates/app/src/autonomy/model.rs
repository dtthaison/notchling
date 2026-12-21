use notchling_engine::delivery::autonomy_level::Level;
use notchling_locale as t;

use super::merge::MergeState;
use super::permissions::PermissionsState;
use serde_json::Value;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Read {
    pub project: String,
    pub level: Level,
    pub local: Level,
    pub repo: Option<Level>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Load {
    #[default]
    Idle,
    Loading,
    Ready(Read),
    Failed(String),
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AutonomyModel {
    pub projects: Vec<(String, String)>,
    pub project: Option<String>,
    pub load: Load,
    pub busy: bool,
    pub error: Option<String>,
    pub merge: MergeState,
    pub permissions: PermissionsState,
}

fn level_at(reply: &Value, key: &str) -> Option<Level> {
    reply
        .get(key)
        .and_then(Value::as_str)
        .and_then(Level::parse)
}

pub fn parse_read(reply: &Value) -> Option<Read> {
    Some(Read {
        project: reply.get("project")?.as_str()?.to_string(),
        level: level_at(reply, "level")?,
        local: level_at(reply, "local")?,
        repo: level_at(reply, "repo"),
    })
}

pub fn projects_of(reply: &Value) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = reply
        .get("projects")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|row| {
            let name = row.get("name").or_else(|| row.get("project"))?.as_str()?;
            let repo = row.get("repo")?.as_str().filter(|r| !r.is_empty())?;
            Some((name.to_string(), repo.to_string()))
        })
        .collect();
    out.sort_by(|a, b| a.1.cmp(&b.1).then_with(|| a.0.cmp(&b.0)));
    out.dedup_by(|a, b| a.1 == b.1);
    out.sort();
    out
}

pub fn title(level: Level) -> &'static str {
    notchling_agent::words::autonomy_title(level)
}

pub fn description(level: Level) -> &'static str {
    match level {
        Level::Ask => t::settings::about_autonomy_ask(),
        Level::Tiered => t::settings::about_autonomy_tiered(),
        Level::Full => t::settings::about_autonomy_full(),
    }
}

pub fn effective_line(read: &Read) -> String {
    t::settings::autonomy_effective(title(read.level))
}

pub fn sources_line(read: &Read) -> String {
    let repo = read.repo.map_or(t::settings::autonomy_not_read(), title);
    t::settings::autonomy_sources(title(read.local), repo)
}

impl AutonomyModel {
    pub fn set_projects(&mut self, reply: &Value) {
        self.projects = projects_of(reply);
        let known = self
            .project
            .as_ref()
            .is_some_and(|p| self.projects.iter().any(|(_, r)| r == p));
        if !known {
            self.project = self.projects.first().map(|(_, repo)| repo.clone());
        }
    }

    pub fn choose(&mut self, repo: &str) -> bool {
        if self.project.as_deref() == Some(repo) {
            return false;
        }
        self.project = Some(repo.to_string());
        self.load = Load::Idle;
        self.error = None;
        self.permissions.switches.clear();
        self.permissions.error = None;
        self.permissions.note = None;
        true
    }

    pub fn begin(&mut self) -> Option<String> {
        let project = self.project.clone()?;
        if !matches!(self.load, Load::Ready(_)) {
            self.load = Load::Loading;
        }
        Some(project)
    }

    pub fn finish(&mut self, project: &str, reply: Result<Value, String>) {
        if self.project.as_deref() != Some(project) {
            return;
        }
        self.load = match reply {
            Ok(reply) => match parse_read(&reply) {
                Some(read) => Load::Ready(read),
                None => Load::Failed(t::settings::autonomy_not_read().to_string()),
            },
            Err(why) => Load::Failed(why),
        };
    }

    pub fn read(&self) -> Option<&Read> {
        match &self.load {
            Load::Ready(read) => Some(read),
            _ => None,
        }
    }

    pub fn pick(&mut self, level: Level) -> Option<(String, Level, Level)> {
        if self.busy {
            return None;
        }
        let read = self.read()?;
        if read.local == level {
            return None;
        }
        let change = (read.project.clone(), level, read.local);
        self.busy = true;
        self.error = None;
        Some(change)
    }

    pub fn picked(&mut self, project: &str, reply: Result<Value, String>) {
        self.busy = false;
        match reply {
            Ok(reply) => self.finish(project, Ok(reply)),
            Err(why) => self.error = Some(why),
        }
    }
}
