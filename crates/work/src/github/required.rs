use super::api::Api;
use super::http::{Request, Transport, JSON};
use super::model::{RunState, NAME_CUT};
use super::types::{Error, Page, Repo};
use super::write::component;
use serde::de::DeserializeOwned;
use serde::Deserialize;

const PER_PAGE: &str = "100";
const MAX_PAGES: u32 = 10;
const CHECKS_RULE: &str = "required_status_checks";
const NOT_ON_PLAN: &str = "make this repository public to enable this feature";
const CHECKS_WITHOUT_NAMES: [&str; 3] = ["code_quality", "code_scanning", "workflows"];

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Required {
    pub names: Vec<String>,
    pub complete: bool,
}

#[derive(Deserialize)]
struct Rule {
    #[serde(rename = "type")]
    kind: String,
    #[serde(default)]
    parameters: Option<Parameters>,
}

#[derive(Deserialize)]
struct Parameters {
    #[serde(default)]
    required_status_checks: Vec<Context>,
}

#[derive(Deserialize)]
struct Context {
    context: String,
}

#[derive(Deserialize)]
struct Branch {
    #[serde(default)]
    protected: Option<bool>,
    #[serde(default)]
    protection: Option<Protection>,
}

#[derive(Deserialize)]
struct Protection {
    #[serde(default)]
    required_status_checks: Option<Contexts>,
}

#[derive(Deserialize)]
struct Contexts {
    #[serde(default)]
    contexts: Vec<String>,
}

#[derive(Deserialize)]
struct Combined {
    #[serde(default)]
    statuses: Vec<Status>,
}

#[derive(Deserialize)]
struct Status {
    context: String,
    state: String,
}

fn cut(name: &str) -> String {
    name.chars().take(NAME_CUT).collect()
}

fn state(word: &str) -> RunState {
    match word {
        "success" => RunState::Passed,
        "pending" => RunState::Pending,
        _ => RunState::Failed,
    }
}

pub fn passes(error: &Error) -> bool {
    matches!(
        error,
        Error::RateLimited(_)
            | Error::Status(429 | 500..=599)
            | Error::Server(_)
            | Error::Timeout
            | Error::Unavailable(_)
    )
}

impl<T: Transport> Api<T> {
    fn read<V: DeserializeOwned>(
        &self,
        request: Request,
        what: &'static str,
    ) -> Result<(V, bool), Error> {
        let response = self.transport().get(&request)?;
        if response.status == 403 && response.body.contains(NOT_ON_PLAN) {
            return Err(Error::Refused(NOT_ON_PLAN));
        }
        let page = self.answer(response, |r| {
            serde_json::from_str(&r.body).map_err(|_| Error::Unreadable(what))
        })?;
        match page {
            Page::Fresh { value, more, .. } => Ok((value, more)),
            Page::NotModified { .. } => Err(Error::Unreadable(what)),
        }
    }

    fn every_page<V: DeserializeOwned>(
        &self,
        path: &str,
        what: &'static str,
    ) -> (Vec<V>, Option<Error>) {
        let mut found = Vec::new();
        for page in 1..=MAX_PAGES {
            let mut request = Request::new(path.to_string(), JSON).query("per_page", PER_PAGE);
            if page > 1 {
                request = request.query("page", &page.to_string());
            }
            match self.read(request, what) {
                Err(error) => return (found, Some(error)),
                Ok((value, more)) => {
                    found.push(value);
                    if !more {
                        return (found, None);
                    }
                }
            }
        }
        (found, Some(Error::Unreadable(what)))
    }

    fn in_the_rules(&self, repo: &Repo, branch: &str) -> Result<(Required, bool), Error> {
        let path = repo.path(&format!("rules/branches/{}", component(branch)));
        let (pages, stopped) = self.every_page::<Vec<Rule>>(&path, "branch rules");
        let mut found = Required {
            names: Vec::new(),
            complete: stopped.is_none(),
        };
        let not_on_plan = matches!(stopped, Some(Error::Refused(NOT_ON_PLAN)));
        if let Some(error) = stopped.filter(passes) {
            return Err(error);
        }
        for rule in pages.into_iter().flatten() {
            if CHECKS_WITHOUT_NAMES.contains(&rule.kind.as_str()) {
                found.complete = false;
            }
            if rule.kind == CHECKS_RULE {
                let listed = rule.parameters.map(|p| p.required_status_checks);
                let names = listed.unwrap_or_default().into_iter().map(|c| c.context);
                found.names.extend(names);
            }
        }
        Ok((found, not_on_plan))
    }

    fn in_the_protection(&self, repo: &Repo, branch: &str) -> Result<(Required, bool), Error> {
        let path = repo.path(&format!("branches/{}", component(branch)));
        let branch: Branch = match self.read(Request::new(path, JSON), "a branch") {
            Ok((branch, _)) => branch,
            Err(error) if passes(&error) => return Err(error),
            Err(_) => return Ok((Required::default(), false)),
        };
        let unprotected = branch.protected == Some(false);
        let found = Required {
            complete: branch.protection.is_some() || branch.protected != Some(true),
            names: branch
                .protection
                .and_then(|protection| protection.required_status_checks)
                .map(|listed| listed.contexts)
                .unwrap_or_default(),
        };
        Ok((found, unprotected))
    }

    pub(super) fn checks_required_on(&self, repo: &Repo, branch: &str) -> Result<Required, Error> {
        if branch.is_empty() {
            return Err(Error::Invalid("branch"));
        }
        let (mut rules, not_on_plan) = self.in_the_rules(repo, branch)?;
        let (older, unprotected) = self.in_the_protection(repo, branch)?;
        rules.complete |= not_on_plan && unprotected;
        let both = rules.names.iter().chain(&older.names);
        let mut names: Vec<String> = both.map(|name| cut(name)).collect();
        names.sort();
        names.dedup();
        Ok(Required {
            names,
            complete: rules.complete && older.complete,
        })
    }

    pub(super) fn statuses_on(
        &self,
        repo: &Repo,
        sha: &str,
    ) -> Result<Vec<(String, RunState)>, Error> {
        let path = repo.path(&format!("commits/{sha}/status"));
        let (pages, stopped) = self.every_page::<Combined>(&path, "commit statuses");
        if let Some(error) = stopped {
            return Err(error);
        }
        Ok(pages
            .into_iter()
            .flat_map(|page| page.statuses)
            .map(|status| (cut(&status.context), state(&status.state)))
            .collect())
    }
}
