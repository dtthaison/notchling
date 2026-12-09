use notchling_engine::claude_mcp::{Kind, Pair, Scope, Spec, PRESETS};
use notchling_local_api::ops;
use notchling_locale as t;
use serde_json::{json, Value};

use crate::acting::Request;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Form {
    Command,
    Address,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Where {
    ThisProject,
    AllProjects,
    Repo,
}

impl Where {
    pub const ALL: [Where; 3] = [Where::ThisProject, Where::AllProjects, Where::Repo];

    pub fn scope(self) -> Scope {
        match self {
            Where::ThisProject => Scope::Local,
            Where::AllProjects => Scope::User,
            Where::Repo => Scope::Project,
        }
    }

    pub fn title(self) -> &'static str {
        match self {
            Where::ThisProject => t::chat::mcp_where_project(),
            Where::AllProjects => t::chat::mcp_where_all(),
            Where::Repo => t::chat::mcp_where_repo(),
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PairRow {
    pub vault: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Signin {
    Waiting,
    SignedIn,
    Failed(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Step {
    Form,
    Adding,
    Added(String),
    SignIn(String, Signin),
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Fields {
    pub name: String,
    pub target: String,
    pub args: String,
    pub keys: Vec<String>,
}

#[derive(Clone, Debug)]
pub struct Card {
    pub project: Option<String>,
    pub form: Form,
    pub place: Where,
    pub rows: Vec<PairRow>,
    pub vault: Vec<String>,
    pub step: Step,
    pub error: Option<String>,
}

pub fn split_words(text: &str) -> Vec<String> {
    let mut words = Vec::new();
    let mut word = String::new();
    let mut open = false;
    let mut quote: Option<char> = None;
    for c in text.chars() {
        match (quote, c) {
            (Some(q), c) if c == q => quote = None,
            (Some(_), c) => word.push(c),
            (None, '"' | '\'') => {
                quote = Some(c);
                open = true;
            }
            (None, c) if c.is_whitespace() => {
                if open {
                    words.push(std::mem::take(&mut word));
                    open = false;
                }
            }
            (None, c) => {
                word.push(c);
                open = true;
            }
        }
    }
    if open {
        words.push(word);
    }
    words
}

pub fn vault_names(reply: &Value) -> Vec<String> {
    reply["entries"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|e| e["name"].as_str().map(str::to_owned))
        .collect()
}

pub fn signin_of(reply: &Value, name: &str) -> Option<Signin> {
    let row = reply["logins"]
        .as_array()?
        .iter()
        .find(|l| l["name"] == json!(name))?;
    match row["state"].as_str()? {
        "waiting" => Some(Signin::Waiting),
        "signed_in" => Some(Signin::SignedIn),
        "failed" => Some(Signin::Failed(
            row["reason"].as_str().unwrap_or_default().to_owned(),
        )),
        _ => None,
    }
}

impl Card {
    pub fn open(project: Option<String>, vault: Vec<String>) -> Card {
        let place = if project.is_some() {
            Where::ThisProject
        } else {
            Where::AllProjects
        };
        Card {
            project,
            form: Form::Command,
            place,
            rows: Vec::new(),
            vault,
            step: Step::Form,
            error: None,
        }
    }

    pub fn signing_in(project: Option<String>, name: &str) -> Card {
        let mut card = Card::open(project, Vec::new());
        card.step = Step::SignIn(name.to_owned(), Signin::Waiting);
        card
    }

    pub fn places(&self) -> Vec<Where> {
        Where::ALL
            .into_iter()
            .filter(|w| self.project.is_some() || *w == Where::AllProjects)
            .collect()
    }

    pub fn pick_form(&mut self, form: Form) {
        if self.form != form {
            self.form = form;
            self.rows.clear();
        }
    }

    pub fn pick_place(&mut self, place: Where) {
        if self.places().contains(&place) {
            self.place = place;
        }
    }

    pub fn add_row(&mut self) {
        self.rows.push(PairRow::default());
    }

    pub fn remove_row(&mut self, index: usize) {
        if index < self.rows.len() {
            self.rows.remove(index);
        }
    }

    pub fn pick_vault(&mut self, index: usize, entry: &str) {
        if let Some(row) = self.rows.get_mut(index) {
            row.vault = if row.vault.as_deref() == Some(entry) {
                None
            } else {
                Some(entry.to_owned())
            };
        }
    }

    pub fn busy(&self) -> bool {
        matches!(self.step, Step::Adding)
    }

    pub fn ready(&self, f: &Fields) -> bool {
        self.step == Step::Form && !f.name.trim().is_empty() && !f.target.trim().is_empty()
    }

    pub fn spec(&self, f: &Fields) -> Result<Spec, String> {
        let name = f.name.trim().to_owned();
        let target = f.target.trim().to_owned();
        if name.is_empty() {
            return Err(t::chat::mcp_need_name().to_owned());
        }
        if target.is_empty() {
            return Err(match self.form {
                Form::Command => t::chat::mcp_need_command(),
                Form::Address => t::chat::mcp_need_address(),
            }
            .to_owned());
        }
        let mut pairs = Vec::new();
        for (row, key) in self.rows.iter().zip(&f.keys) {
            let key = key.trim();
            if key.is_empty() {
                return Err(t::chat::mcp_need_key().to_owned());
            }
            let Some(entry) = &row.vault else {
                return Err(t::chat::mcp_need_vault().to_owned());
            };
            pairs.push(Pair {
                key: key.to_owned(),
                value: None,
                vault: Some(entry.clone()),
            });
        }
        let spec = match self.form {
            Form::Command => Spec {
                name,
                kind: Kind::Stdio,
                command: Some(target),
                args: split_words(&f.args),
                url: None,
                env: pairs,
                headers: Vec::new(),
                scope: self.place.scope(),
            },
            Form::Address => Spec {
                name,
                kind: Kind::Http,
                command: None,
                args: Vec::new(),
                url: Some(target),
                env: Vec::new(),
                headers: pairs,
                scope: self.place.scope(),
            },
        };
        spec.check()?;
        Ok(spec)
    }

    fn with_project(&self, mut args: Value) -> Value {
        if let Some(project) = &self.project {
            args["project"] = json!(project);
        }
        args
    }

    pub fn add_request(&self, f: &Fields) -> Result<Request, String> {
        let spec = self.spec(f)?;
        let value = serde_json::to_value(&spec).map_err(|e| e.to_string())?;
        Ok(Request {
            op: ops::CLAUDE_MCP_ADD,
            args: self.with_project(json!({"spec": value})),
        })
    }

    pub fn preset_request(&self, id: &str) -> Request {
        Request {
            op: ops::CLAUDE_MCP_ADD,
            args: self.with_project(json!({"preset": id, "scope": self.place.scope().word()})),
        }
    }

    pub fn login_request(&self, name: &str) -> Request {
        Request {
            op: ops::CLAUDE_MCP_LOGIN,
            args: self.with_project(json!({"name": name})),
        }
    }

    pub fn poll_request(&self, name: &str) -> Request {
        Request {
            op: ops::CLAUDE_MCP_LIST,
            args: self.with_project(json!({"name": name})),
        }
    }

    pub fn begin(&mut self) -> bool {
        if self.step != Step::Form {
            return false;
        }
        self.step = Step::Adding;
        self.error = None;
        true
    }

    pub fn added(&mut self, name: &str, reply: &Value) {
        if reply["signIn"] == json!(true) {
            self.step = Step::SignIn(name.to_owned(), Signin::Waiting);
        } else {
            self.step = Step::Added(name.to_owned());
        }
    }

    pub fn failed(&mut self, message: String) {
        self.step = Step::Form;
        self.error = Some(message);
    }

    pub fn polled(&mut self, reply: &Result<Value, String>) -> bool {
        let Step::SignIn(name, state) = &mut self.step else {
            return false;
        };
        match reply {
            Ok(reply) => {
                if let Some(next) = signin_of(reply, name) {
                    *state = next;
                }
            }
            Err(e) => *state = Signin::Failed(e.clone()),
        }
        *state == Signin::Waiting
    }

    pub fn status(&self) -> Option<String> {
        match &self.step {
            Step::Form => None,
            Step::Adding => Some(t::chat::mcp_adding().to_owned()),
            Step::Added(name) => Some(t::chat::mcp_added(name)),
            Step::SignIn(name, Signin::Waiting) => Some(format!(
                "{} {}",
                t::chat::mcp_signin_needed(name),
                t::chat::mcp_signin_waiting()
            )),
            Step::SignIn(_, Signin::SignedIn) => Some(t::chat::mcp_signed_in().to_owned()),
            Step::SignIn(_, Signin::Failed(reason)) => Some(t::chat::mcp_signin_failed(reason)),
        }
    }

    pub fn problem(&self) -> bool {
        self.error.is_some() || matches!(self.step, Step::SignIn(_, Signin::Failed(_)))
    }
}

pub fn preset_title(id: &str) -> String {
    match id {
        "notion" => t::chat::mcp_preset_notion(),
        "linear" => t::chat::mcp_preset_linear(),
        "sentry" => t::chat::mcp_preset_sentry(),
        "atlassian" => t::chat::mcp_preset_atlassian(),
        "asana" => t::chat::mcp_preset_asana(),
        other => other,
    }
    .to_owned()
}

pub fn presets() -> Vec<(&'static str, String, &'static str)> {
    PRESETS
        .iter()
        .map(|p| (p.id, preset_title(p.id), p.url))
        .collect()
}

#[cfg(test)]
#[path = "mcp_add_tests.rs"]
mod tests;
