use notchling_locale as t;
use serde_json::Value;

use super::new_session::{NewSession, Pick};
use crate::accounts::agent::parse_endpoint;
use crate::acting::Request;

pub const SHOWN: usize = 8;
const LONGEST: usize = 120;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ModelField {
    pub typed: String,
    pub checking: Option<String>,
    pub said: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ModelRows {
    pub rows: Vec<usize>,
    pub more: usize,
    pub enter: Option<usize>,
    pub unlisted: Option<String>,
}

fn names_a_model(text: &str) -> bool {
    !text.is_empty()
        && text.len() <= LONGEST
        && text.chars().all(|c| !c.is_control() && !c.is_whitespace())
}

impl NewSession {
    pub fn type_model(&mut self, text: &str) {
        if self.busy() {
            return;
        }
        self.agent.field = ModelField {
            typed: text.to_owned(),
            ..ModelField::default()
        };
    }

    pub fn model_rows(&self) -> ModelRows {
        let models = self.agent_models();
        let typed = self.agent.field.typed.trim();
        let lower = typed.to_lowercase();
        let words: Vec<&str> = lower.split_whitespace().collect();
        let found: Vec<usize> = models
            .iter()
            .enumerate()
            .filter(|(_, name)| {
                let name = name.to_lowercase();
                words.iter().all(|word| name.contains(word))
            })
            .map(|(i, _)| i)
            .collect();
        let mut rows: Vec<usize> = found.iter().copied().take(SHOWN).collect();
        let exact = models.iter().position(|name| name == typed);
        let first = if words.is_empty() {
            self.agent.model
        } else {
            exact
        };
        if let Some(first) = first.filter(|i| !rows.contains(i)) {
            rows.insert(0, first);
        }
        ModelRows {
            more: found.len().saturating_sub(rows.len()),
            enter: exact
                .or(rows.first().copied())
                .filter(|_| !words.is_empty()),
            rows,
            unlisted: (exact.is_none() && names_a_model(typed)).then(|| typed.to_owned()),
        }
    }

    pub fn enter_model(&mut self) -> Option<Request> {
        match self.model_rows().enter {
            Some(i) => {
                self.pick_model(i);
                None
            }
            None => self.check_model(),
        }
    }

    pub fn check_model(&mut self) -> Option<Request> {
        if self.busy() || self.agent.field.checking.is_some() {
            return None;
        }
        let name = self.model_rows().unlisted?;
        let request = Request::endpoint_test(self.agent_endpoint()?, &name);
        self.agent.field.checking = Some(name);
        self.agent.field.said = None;
        self.reset_stage();
        Some(request)
    }

    pub fn model_checked(&mut self, endpoint: &str, name: &str, reply: Result<Value, String>) {
        let waited = self.agent_endpoint() == Some(endpoint)
            && self.agent.field.checking.as_deref() == Some(name);
        let served = match &reply {
            Ok(reply) => self.learn_models(endpoint, name, reply),
            Err(_) => None,
        };
        if !waited {
            return;
        }
        self.agent.field.checking = None;
        if let Some(i) = served {
            self.agent.model = Some(i);
            self.agent.field.typed.clear();
        }
        let answer = match reply {
            Err(message) => Some(message),
            Ok(reply) if reply["probe"]["ok"] == true => served
                .is_none()
                .then(|| t::chat::sheet_agent_model_changed(endpoint, name)),
            Ok(reply) => {
                let said = reply["probe"]["error"].as_str().unwrap_or_default().trim();
                Some(match (said.is_empty(), served) {
                    (true, _) => t::chat::sheet_agent_model_refused(endpoint, name),
                    _ if reply["probe"]["reachable"] != true => said.to_owned(),
                    (false, Some(_)) => t::chat::sheet_agent_model_busy(endpoint, said),
                    (false, None) => t::chat::sheet_agent_model_said(endpoint, said),
                })
            }
        };
        self.agent.field.said = answer;
    }

    fn learn_models(&mut self, endpoint: &str, name: &str, reply: &Value) -> Option<usize> {
        let offered = parse_endpoint(&reply["endpoint"])?.models;
        let picked = (self.agent_endpoint() == Some(endpoint))
            .then(|| self.agent_model().map(str::to_owned))
            .flatten();
        let row = self.accounts.iter_mut().find_map(|a| match &mut a.pick {
            Pick::Agent {
                endpoint: of,
                models,
                ..
            } if of == endpoint => Some(models),
            _ => None,
        })?;
        if !offered.is_empty() {
            *row = offered;
        }
        let served = row.iter().position(|model| model == name);
        if let Some(picked) = picked {
            self.agent.model = row.iter().position(|model| *model == picked).or(Some(0));
        }
        served
    }
}

#[cfg(test)]
#[path = "new_session_model_tests.rs"]
mod tests;
