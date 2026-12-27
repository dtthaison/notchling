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
const CHECKS_WITHOUT_NAMES: [&str; 3] = ["code_quality", "code_scanning", "workflows"];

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
    protected: bool,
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

impl<T: Transport> Api<T> {
    fn read<V: DeserializeOwned>(
        &self,
        request: Request,
        what: &'static str,
    ) -> Result<(V, bool), Error> {
        let page = self.fetch(request, |r| {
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
    ) -> Result<Vec<V>, Error> {
        let mut found = Vec::new();
        for page in 1..=MAX_PAGES {
            let mut request = Request::new(path.to_string(), JSON).query("per_page", PER_PAGE);
            if page > 1 {
                request = request.query("page", &page.to_string());
            }
            let (value, more) = self.read(request, what)?;
            found.push(value);
            if !more {
                return Ok(found);
            }
        }
        Err(Error::Unreadable(what))
    }

    fn in_the_rules(&self, repo: &Repo, branch: &str) -> Result<Vec<String>, Error> {
        let path = repo.path(&format!("rules/branches/{}", component(branch)));
        let rules: Vec<Vec<Rule>> = self.every_page(&path, "branch rules")?;
        let mut names = Vec::new();
        for rule in rules.into_iter().flatten() {
            if CHECKS_WITHOUT_NAMES.contains(&rule.kind.as_str()) {
                return Err(Error::Unreadable("a rule that names no check"));
            }
            if rule.kind == CHECKS_RULE {
                let listed = rule.parameters.map(|p| p.required_status_checks);
                names.extend(listed.unwrap_or_default().into_iter().map(|c| c.context));
            }
        }
        Ok(names)
    }

    fn in_the_protection(&self, repo: &Repo, branch: &str) -> Result<Vec<String>, Error> {
        let path = repo.path(&format!("branches/{}", component(branch)));
        let (branch, _): (Branch, bool) = self.read(Request::new(path, JSON), "a branch")?;
        match branch.protection {
            Some(protection) => Ok(protection
                .required_status_checks
                .map(|listed| listed.contexts)
                .unwrap_or_default()),
            None if branch.protected => Err(Error::Unreadable("branch protection")),
            None => Ok(Vec::new()),
        }
    }

    pub(super) fn checks_required_on(
        &self,
        repo: &Repo,
        branch: &str,
    ) -> Result<Vec<String>, Error> {
        if branch.is_empty() {
            return Err(Error::Invalid("branch"));
        }
        let mut names = self.in_the_rules(repo, branch)?;
        names.extend(self.in_the_protection(repo, branch)?);
        let mut names: Vec<String> = names.iter().map(|name| cut(name)).collect();
        names.sort();
        names.dedup();
        Ok(names)
    }

    pub(super) fn statuses_on(
        &self,
        repo: &Repo,
        sha: &str,
    ) -> Result<Vec<(String, RunState)>, Error> {
        let path = repo.path(&format!("commits/{sha}/status"));
        let pages: Vec<Combined> = self.every_page(&path, "commit statuses")?;
        Ok(pages
            .into_iter()
            .flat_map(|page| page.statuses)
            .map(|status| (cut(&status.context), state(&status.state)))
            .collect())
    }
}
