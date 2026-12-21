use super::config::branch_ok;
use super::date::ymd;
use super::model::{Fetched, MergedPull, PullChanges, Run};
use super::wire;
use crate::github::http::{JSON, RAW};
use crate::github::{Api, Error, Page, Repo, Request, Transport};
use std::collections::HashSet;

pub const MAX_PAGES: u32 = 30;
const PER_PAGE: &str = "100";
const FULL: usize = 100;
const CONFIG_PATH: &str = "contents/.notchling/delivery.json";

pub trait Source: Send + Sync {
    fn default_branch(&self, repo: &Repo) -> Result<String, Error>;
    fn config_text(&self, repo: &Repo, branch: &str) -> Result<Option<String>, Error>;
    fn merged_pulls(
        &self,
        repo: &Repo,
        branch: &str,
        since: u64,
    ) -> Result<Fetched<Vec<MergedPull>>, Error>;
    fn runs(&self, repo: &Repo, since: u64) -> Result<Fetched<Vec<Run>>, Error>;
    fn issue_created(&self, repo: &Repo, number: u64) -> Result<Option<u64>, Error>;
    fn file_text(&self, _: &Repo, _: &str, _: &str) -> Result<Option<String>, Error> {
        Err(Error::Unreadable("a source that reads files"))
    }
    fn recent_changes(
        &self,
        _repo: &Repo,
        _branch: &str,
        _count: usize,
    ) -> Result<Fetched<Vec<PullChanges>>, Error> {
        Err(Error::Unreadable("a source that lists changes"))
    }
}

pub const FILE_PAGES: u32 = 3;

fn path_ok(path: &str) -> bool {
    !path.is_empty()
        && path.len() <= 200
        && !path.starts_with('/')
        && path
            .split('/')
            .all(|part| !part.is_empty() && part != "." && part != "..")
        && path
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '/' | '.' | '_' | '-'))
}

fn fresh<V>(page: Page<V>) -> Result<V, Error> {
    match page {
        Page::Fresh { value, .. } => Ok(value),
        Page::NotModified { .. } => Err(Error::Unreadable("not modified")),
    }
}

fn missing<V>(result: Result<V, Error>) -> Result<Option<V>, Error> {
    match result {
        Ok(value) => Ok(Some(value)),
        Err(Error::NotFound) => Ok(None),
        Err(error) => Err(error),
    }
}

impl<T: Transport> Source for Api<T> {
    fn default_branch(&self, repo: &Repo) -> Result<String, Error> {
        let request = Request::new(format!("repos/{}", repo.full()), JSON);
        fresh(self.fetch(request, |r| wire::default_branch(&r.body))?)
    }

    fn config_text(&self, repo: &Repo, branch: &str) -> Result<Option<String>, Error> {
        if !branch_ok(branch) {
            return Err(Error::Invalid("branch"));
        }
        let request = Request::new(repo.path(CONFIG_PATH), RAW).query("ref", branch);
        missing(self.fetch(request, |r| Ok(r.body.clone())).and_then(fresh))
    }

    fn file_text(&self, repo: &Repo, branch: &str, path: &str) -> Result<Option<String>, Error> {
        if !branch_ok(branch) || !path_ok(path) {
            return Err(Error::Invalid("path"));
        }
        let request =
            Request::new(repo.path(&format!("contents/{path}")), RAW).query("ref", branch);
        missing(self.fetch(request, |r| Ok(r.body.clone())).and_then(fresh))
    }

    fn merged_pulls(
        &self,
        repo: &Repo,
        branch: &str,
        since: u64,
    ) -> Result<Fetched<Vec<MergedPull>>, Error> {
        let mut value: Vec<MergedPull> = Vec::new();
        let mut seen = HashSet::new();
        let mut truncated = false;
        for page in 1..=MAX_PAGES {
            let request = Request::new(repo.path("pulls"), JSON)
                .query("state", "closed")
                .query("sort", "updated")
                .query("direction", "desc")
                .query("per_page", PER_PAGE)
                .query("page", &page.to_string());
            let got = fresh(self.fetch(request, |r| wire::pulls(&r.body))?)?;
            value.extend(
                got.merged
                    .into_iter()
                    .filter(|(pull, base)| base == branch && pull.merged >= since)
                    .map(|(pull, _)| pull)
                    .filter(|pull| seen.insert(pull.number)),
            );
            let older = got.oldest_updated.is_some_and(|updated| updated < since);
            if older || got.count < FULL {
                break;
            }
            truncated = page == MAX_PAGES;
        }
        Ok(Fetched { value, truncated })
    }

    fn runs(&self, repo: &Repo, since: u64) -> Result<Fetched<Vec<Run>>, Error> {
        let created = format!(">={}", ymd(since));
        let mut value: Vec<Run> = Vec::new();
        let mut seen = HashSet::new();
        let mut truncated = false;
        let mut fetched = 0u64;
        let mut total = 0u64;
        for page in 1..=MAX_PAGES {
            let request = Request::new(repo.path("actions/runs"), JSON)
                .query("status", "completed")
                .query("created", &created)
                .query("per_page", PER_PAGE)
                .query("page", &page.to_string());
            let got = fresh(self.fetch(request, |r| wire::runs(&r.body))?)?;
            fetched += got.count as u64;
            total = total.max(got.total);
            value.extend(
                got.runs
                    .into_iter()
                    .filter(|run| run.created >= since)
                    .filter(|run| seen.insert(run.id)),
            );
            if got.count < FULL {
                break;
            }
            truncated = page == MAX_PAGES;
        }
        Ok(Fetched {
            value,
            truncated: truncated || total > fetched,
        })
    }

    fn issue_created(&self, repo: &Repo, number: u64) -> Result<Option<u64>, Error> {
        if number == 0 {
            return Err(Error::Invalid("number"));
        }
        let request = Request::new(repo.path(&format!("issues/{number}")), JSON);
        missing(
            self.fetch(request, |r| wire::issue_created(&r.body))
                .and_then(fresh),
        )
    }

    fn recent_changes(
        &self,
        repo: &Repo,
        branch: &str,
        count: usize,
    ) -> Result<Fetched<Vec<PullChanges>>, Error> {
        if !branch_ok(branch) {
            return Err(Error::Invalid("branch"));
        }
        let request = Request::new(repo.path("pulls"), JSON)
            .query("state", "closed")
            .query("sort", "updated")
            .query("direction", "desc")
            .query("per_page", PER_PAGE);
        let got = fresh(self.fetch(request, |r| wire::pulls(&r.body))?)?;
        let mut merged: Vec<MergedPull> = got
            .merged
            .into_iter()
            .filter(|(_, base)| base == branch)
            .map(|(pull, _)| pull)
            .collect();
        merged.sort_by(|a, b| b.merged.cmp(&a.merged).then(b.number.cmp(&a.number)));
        let mut truncated = merged.len() > count;
        merged.truncate(count);
        let mut value = Vec::new();
        for pull in merged {
            let info = fresh(self.fetch(
                Request::new(repo.path(&format!("pulls/{}", pull.number)), JSON),
                |r| wire::pull_info(&r.body),
            )?)?;
            let mut files = Vec::new();
            let mut cut = false;
            for page in 1..=FILE_PAGES {
                let request =
                    Request::new(repo.path(&format!("pulls/{}/files", pull.number)), JSON)
                        .query("per_page", PER_PAGE)
                        .query("page", &page.to_string());
                let got = fresh(self.fetch(request, |r| wire::pull_files(&r.body))?)?;
                files.extend(got.files);
                if got.count < FULL {
                    break;
                }
                cut = page == FILE_PAGES;
            }
            truncated |= cut;
            value.push(PullChanges {
                number: pull.number,
                title: info.title,
                commits: info.commits,
                files,
                files_cut: cut,
            });
        }
        Ok(Fetched { value, truncated })
    }
}
