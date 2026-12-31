use super::http::{GraphQl, Request, Response, Transport, DIFF, JSON};
use super::issues::{self, Comment, IssueStatus};
use super::model::{
    Branch, CheckSummary, Diff, EditHistory, Issue, Pull, PullFile, RunState, TimelinePage,
    MAX_REVIEW_DIFF,
};
use super::required::Required;
use super::types::{Error, Etag, Page, Repo};
use super::wire;

const PER_PAGE: &str = "100";
const LABEL_MAX: usize = 50;
const MAX_PAGE: u32 = 50;
const MAX_BRANCH_PAGES: u32 = 10;
const MAX_CHECK_PAGES: u32 = 30;

pub trait GitHub: Send + Sync {
    fn open_pulls(&self, repo: &Repo, etag: Option<&Etag>) -> Result<Page<Vec<Pull>>, Error>;
    fn pull_files(
        &self,
        repo: &Repo,
        number: u64,
        etag: Option<&Etag>,
    ) -> Result<Page<Vec<PullFile>>, Error>;
    fn branches_matching(
        &self,
        repo: &Repo,
        prefix: &str,
        etag: Option<&Etag>,
    ) -> Result<Page<Vec<Branch>>, Error>;
    fn pull_closing(&self, repo: &Repo, number: u64) -> Result<Vec<u64>, Error>;
    fn pull_diff(&self, repo: &Repo, number: u64, etag: Option<&Etag>)
        -> Result<Page<Diff>, Error>;
    fn review_diff(&self, repo: &Repo, number: u64) -> Result<Page<Diff>, Error> {
        self.pull_diff(repo, number, None)
    }
    fn pull(&self, repo: &Repo, number: u64, etag: Option<&Etag>) -> Result<Page<Pull>, Error>;
    fn issue(&self, repo: &Repo, number: u64, etag: Option<&Etag>) -> Result<Page<Issue>, Error>;
    fn issues_with_label(
        &self,
        repo: &Repo,
        label: &str,
        etag: Option<&Etag>,
    ) -> Result<Page<Vec<Issue>>, Error>;
    fn open_issues(&self, repo: &Repo, etag: Option<&Etag>) -> Result<Page<Vec<Issue>>, Error>;
    fn issues_since(
        &self,
        repo: &Repo,
        since: Option<&str>,
        etag: Option<&Etag>,
    ) -> Result<Page<Vec<Issue>>, Error>;
    fn closed_issues(&self, repo: &Repo, etag: Option<&Etag>) -> Result<Page<Vec<Issue>>, Error>;
    fn issue_comments(&self, repo: &Repo, number: u64) -> Result<Vec<Comment>, Error>;
    fn issue_status(
        &self,
        repo: &Repo,
        number: u64,
        include_statuses: bool,
    ) -> Result<IssueStatus, Error>;
    fn issue_timeline(
        &self,
        repo: &Repo,
        number: u64,
        page: u32,
    ) -> Result<Page<TimelinePage>, Error>;
    fn issue_edits(&self, repo: &Repo, number: u64) -> Result<Page<EditHistory>, Error>;
    fn check_runs(
        &self,
        repo: &Repo,
        sha: &str,
        etag: Option<&Etag>,
    ) -> Result<Page<CheckSummary>, Error>;
    fn default_branch_ci(
        &self,
        repo: &Repo,
        etag: Option<&Etag>,
    ) -> Result<Page<CheckSummary>, Error>;
    fn file_at(&self, _repo: &Repo, _path: &str, _git_ref: &str) -> Result<Option<String>, Error> {
        Err(Error::Unavailable("file_at"))
    }
    fn required_checks(&self, _repo: &Repo, _branch: &str) -> Result<Required, Error> {
        Err(Error::Unavailable("required_checks"))
    }
    fn commit_statuses(&self, _repo: &Repo, _sha: &str) -> Result<Vec<(String, RunState)>, Error> {
        Err(Error::Unavailable("commit_statuses"))
    }
    fn failed_logs(
        &self,
        _repo: &Repo,
        _sha: &str,
        _most: usize,
    ) -> Result<Vec<(String, Option<String>)>, Error> {
        Err(Error::Unavailable("failed_logs"))
    }
}

pub struct Api<T: Transport> {
    transport: T,
    clock: Box<dyn Fn() -> u64 + Send + Sync>,
}

pub fn system_clock() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

fn valid_since(since: &str) -> Result<(), Error> {
    let ok = (1..=40).contains(&since.len())
        && since
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b':' | b'.' | b'+'));
    if !ok {
        return Err(Error::Invalid("since must be a timestamp"));
    }
    Ok(())
}

fn valid_number(number: u64) -> Result<(), Error> {
    if number == 0 {
        return Err(Error::Invalid("number must be positive"));
    }
    Ok(())
}

fn valid_sha(sha: &str) -> Result<(), Error> {
    let ok = matches!(sha.len(), 40 | 64)
        && sha
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b));
    if ok {
        Ok(())
    } else {
        Err(Error::Invalid("sha must be 40 or 64 lowercase hex digits"))
    }
}

fn valid_prefix(prefix: &str) -> Result<(), Error> {
    let ok = (1..=LABEL_MAX).contains(&prefix.len())
        && prefix
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'/' | b'-' | b'_' | b'.'))
        && !prefix.starts_with('/')
        && !prefix.contains("..");
    if ok {
        Ok(())
    } else {
        Err(Error::Invalid("prefix has odd characters"))
    }
}

fn valid_label(label: &str) -> Result<(), Error> {
    let ok = (1..=LABEL_MAX).contains(&label.chars().count())
        && label
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, ' ' | ':' | '_' | '.' | '-' | '/'));
    if ok {
        Ok(())
    } else {
        Err(Error::Invalid("label has odd characters"))
    }
}

impl<T: Transport> Api<T> {
    pub fn new(transport: T) -> Api<T> {
        Api {
            transport,
            clock: Box::new(system_clock),
        }
    }

    pub fn with_clock(mut self, clock: impl Fn() -> u64 + Send + Sync + 'static) -> Api<T> {
        self.clock = Box::new(clock);
        self
    }

    pub fn transport(&self) -> &T {
        &self.transport
    }

    pub(crate) fn fetch<V>(
        &self,
        request: Request,
        parse: impl FnOnce(&Response) -> Result<V, Error>,
    ) -> Result<Page<V>, Error> {
        let response = self.transport.get(&request)?;
        self.answer(response, parse)
    }

    pub(crate) fn answer<V>(
        &self,
        response: Response,
        parse: impl FnOnce(&Response) -> Result<V, Error>,
    ) -> Result<Page<V>, Error> {
        let rate = response.rate();
        let status = response.status;
        match status {
            304 => Ok(Page::NotModified { rate }),
            200..=299 => Ok(Page::Fresh {
                value: parse(&response)?,
                etag: response.etag(),
                more: response.has_next(),
                rate,
            }),
            _ if rate.limited(status) => {
                Err(Error::RateLimited(rate.backoff(status, (self.clock)())))
            }
            404 | 410 => Err(Error::NotFound),
            401 | 403 => Err(Error::Forbidden),
            500..=599 => Err(Error::Server(status)),
            _ => Err(Error::Status(status)),
        }
    }

    fn checks(&self, request: Request) -> Result<Page<CheckSummary>, Error> {
        self.fetch(request.query("per_page", PER_PAGE), |r| {
            wire::checks(&r.body)
        })
    }
}

impl<T: Transport> GitHub for Api<T> {
    fn file_at(&self, repo: &Repo, path: &str, git_ref: &str) -> Result<Option<String>, Error> {
        if path.split('/').any(|p| p.is_empty() || p == "..") || git_ref.is_empty() {
            return Err(Error::Unavailable("file_at"));
        }
        let parts: Vec<String> = path.split('/').map(super::write::component).collect();
        let request = Request::new(
            repo.path(&format!("contents/{}", parts.join("/"))),
            super::http::RAW,
        )
        .query("ref", git_ref);
        match self.fetch(request, |r| Ok(r.body.clone())) {
            Ok(Page::Fresh { value, .. }) => Ok(Some(value)),
            Ok(Page::NotModified { .. }) | Err(Error::NotFound) => Ok(None),
            Err(error) => Err(error),
        }
    }

    fn required_checks(&self, repo: &Repo, branch: &str) -> Result<Required, Error> {
        self.checks_required_on(repo, branch)
    }

    fn commit_statuses(&self, repo: &Repo, sha: &str) -> Result<Vec<(String, RunState)>, Error> {
        valid_sha(sha)?;
        self.statuses_on(repo, sha)
    }

    fn failed_logs(
        &self,
        repo: &Repo,
        sha: &str,
        most: usize,
    ) -> Result<Vec<(String, Option<String>)>, Error> {
        valid_sha(sha)?;
        let request = Request::new(repo.path(&format!("commits/{sha}/check-runs")), JSON)
            .query("per_page", PER_PAGE);
        let Page::Fresh { value: runs, .. } = self.fetch(request, |r| wire::check_page(&r.body))?
        else {
            return Err(Error::Unreadable("check runs"));
        };
        Ok(wire::failed_jobs(runs, most)
            .into_iter()
            .map(|(job, name)| {
                let logs = Request::new(repo.path(&format!("actions/jobs/{job}/logs")), JSON);
                match self.fetch(logs, |r| Ok(r.body.clone())) {
                    Ok(Page::Fresh { value, .. }) => (name, Some(value)),
                    _ => (name, None),
                }
            })
            .collect())
    }

    fn open_pulls(&self, repo: &Repo, etag: Option<&Etag>) -> Result<Page<Vec<Pull>>, Error> {
        let request = Request::new(repo.path("pulls"), JSON)
            .query("state", "open")
            .query("sort", "updated")
            .query("direction", "desc")
            .query("per_page", PER_PAGE)
            .etag(etag);
        self.fetch(request, |r| wire::pulls(&r.body))
    }

    fn pull_files(
        &self,
        repo: &Repo,
        number: u64,
        etag: Option<&Etag>,
    ) -> Result<Page<Vec<PullFile>>, Error> {
        valid_number(number)?;
        let request = Request::new(repo.path(&format!("pulls/{number}/files")), JSON)
            .query("per_page", PER_PAGE)
            .etag(etag);
        self.fetch(request, |r| wire::files(&r.body))
    }

    fn branches_matching(
        &self,
        repo: &Repo,
        prefix: &str,
        etag: Option<&Etag>,
    ) -> Result<Page<Vec<Branch>>, Error> {
        valid_prefix(prefix)?;
        let request = Request::new(
            repo.path(&format!("git/matching-refs/heads/{prefix}")),
            JSON,
        )
        .query("per_page", PER_PAGE)
        .etag(etag);
        let first = self.fetch(request, |r| wire::branches(&r.body))?;
        let Page::Fresh {
            mut value,
            etag,
            more,
            rate,
        } = first
        else {
            return Ok(first);
        };
        let mut more = more;
        for page in 2..=MAX_BRANCH_PAGES {
            if !more {
                break;
            }
            let request = Request::new(
                repo.path(&format!("git/matching-refs/heads/{prefix}")),
                JSON,
            )
            .query("per_page", PER_PAGE)
            .query("page", &page.to_string());
            match self.fetch(request, |r| wire::branches(&r.body))? {
                Page::Fresh {
                    value: rest,
                    more: next,
                    ..
                } => {
                    value.extend(rest);
                    more = next;
                }
                Page::NotModified { .. } => break,
            }
        }
        Ok(Page::Fresh {
            value,
            etag,
            more,
            rate,
        })
    }

    fn pull_closing(&self, repo: &Repo, number: u64) -> Result<Vec<u64>, Error> {
        valid_number(number)?;
        let request = GraphQl {
            owner: repo.owner().into(),
            name: repo.name().into(),
            number,
            query: issues::PULL_CLOSING,
        };
        let full = repo.full();
        let response = self.transport.graphql(&request)?;
        self.answer(response, |r| issues::closing(&r.body, &full))?
            .fresh()
            .ok_or(Error::Unreadable("closing references"))
    }

    fn pull(&self, repo: &Repo, number: u64, etag: Option<&Etag>) -> Result<Page<Pull>, Error> {
        valid_number(number)?;
        let request = Request::new(repo.path(&format!("pulls/{number}")), JSON).etag(etag);
        self.fetch(request, |r| wire::one_pull(&r.body))
    }

    fn pull_diff(
        &self,
        repo: &Repo,
        number: u64,
        etag: Option<&Etag>,
    ) -> Result<Page<Diff>, Error> {
        valid_number(number)?;
        let request = Request::new(repo.path(&format!("pulls/{number}")), DIFF).etag(etag);
        self.fetch(request, |r| Ok(wire::diff(&r.body)))
    }

    fn review_diff(&self, repo: &Repo, number: u64) -> Result<Page<Diff>, Error> {
        valid_number(number)?;
        let request =
            Request::new(repo.path(&format!("pulls/{number}")), DIFF).keeping(MAX_REVIEW_DIFF);
        self.fetch(request, |r| Ok(wire::diff_within(&r.body, MAX_REVIEW_DIFF)))
    }

    fn issue(&self, repo: &Repo, number: u64, etag: Option<&Etag>) -> Result<Page<Issue>, Error> {
        valid_number(number)?;
        let request = Request::new(repo.path(&format!("issues/{number}")), JSON).etag(etag);
        self.fetch(request, |r| wire::one_issue(&r.body))
    }

    fn issues_with_label(
        &self,
        repo: &Repo,
        label: &str,
        etag: Option<&Etag>,
    ) -> Result<Page<Vec<Issue>>, Error> {
        valid_label(label)?;
        let request = Request::new(repo.path("issues"), JSON)
            .query("labels", label)
            .query("state", "open")
            .query("sort", "updated")
            .query("direction", "desc")
            .query("per_page", PER_PAGE)
            .etag(etag);
        self.fetch(request, |r| wire::issues(&r.body))
    }

    fn open_issues(&self, repo: &Repo, etag: Option<&Etag>) -> Result<Page<Vec<Issue>>, Error> {
        let request = Request::new(repo.path("issues"), JSON)
            .query("state", "open")
            .query("sort", "created")
            .query("direction", "desc")
            .query("per_page", PER_PAGE)
            .etag(etag);
        self.fetch(request, |r| wire::issues(&r.body))
    }

    fn issues_since(
        &self,
        repo: &Repo,
        since: Option<&str>,
        etag: Option<&Etag>,
    ) -> Result<Page<Vec<Issue>>, Error> {
        let request = Request::new(repo.path("issues"), JSON);
        let request = match since {
            Some(since) => {
                valid_since(since)?;
                request.query("state", "all").query("since", since)
            }
            None => request.query("state", "open"),
        };
        let request = request
            .query("sort", "updated")
            .query("direction", "asc")
            .query("per_page", PER_PAGE)
            .etag(etag);
        self.fetch(request, |r| wire::issues(&r.body))
    }

    fn closed_issues(&self, repo: &Repo, etag: Option<&Etag>) -> Result<Page<Vec<Issue>>, Error> {
        let request = Request::new(repo.path("issues"), JSON)
            .query("state", "closed")
            .query("sort", "updated")
            .query("direction", "desc")
            .query("per_page", PER_PAGE)
            .etag(etag);
        self.fetch(request, |r| wire::issues(&r.body))
    }

    fn check_runs(
        &self,
        repo: &Repo,
        sha: &str,
        etag: Option<&Etag>,
    ) -> Result<Page<CheckSummary>, Error> {
        valid_sha(sha)?;
        let request = Request::new(repo.path(&format!("commits/{sha}/check-runs")), JSON)
            .query("per_page", PER_PAGE);
        let first = self.fetch(request.clone().etag(etag), |r| wire::check_page(&r.body))?;
        let (mut runs, etag, mut more, rate) = match first {
            Page::Fresh {
                value,
                etag,
                more,
                rate,
            } => (value, etag, more, rate),
            Page::NotModified { rate } => return Ok(Page::NotModified { rate }),
        };
        let etag = etag.filter(|_| !more);
        let mut page = 1;
        while more && page < MAX_CHECK_PAGES {
            page += 1;
            let request = request.clone().query("page", &page.to_string());
            let Page::Fresh {
                value, more: next, ..
            } = self.fetch(request, |r| wire::check_page(&r.body))?
            else {
                return Err(Error::Unreadable("check runs"));
            };
            runs.add(value);
            more = next;
        }
        Ok(Page::Fresh {
            value: wire::summary(runs),
            etag,
            more,
            rate,
        })
    }

    fn issue_comments(&self, repo: &Repo, number: u64) -> Result<Vec<Comment>, Error> {
        valid_number(number)?;
        let mut comments = Vec::new();
        for page in 1..=MAX_PAGE {
            let request = Request::new(repo.path(&format!("issues/{number}/comments")), JSON)
                .query("per_page", PER_PAGE)
                .query("page", &page.to_string());
            let Page::Fresh { value, more, .. } =
                self.fetch(request, |r| issues::comments(&r.body))?
            else {
                return Err(Error::Unreadable("issue comments"));
            };
            comments.extend(value);
            if !more {
                return Ok(comments);
            }
        }
        Err(Error::Unreadable("too many comments"))
    }

    fn issue_status(
        &self,
        repo: &Repo,
        number: u64,
        include_statuses: bool,
    ) -> Result<IssueStatus, Error> {
        valid_number(number)?;
        let request = GraphQl {
            owner: repo.owner().into(),
            name: repo.name().into(),
            number,
            query: if include_statuses {
                issues::PLANNING_STATUSES
            } else {
                issues::ISSUE_STATUS
            },
        };
        let response = self.transport.graphql(&request)?;
        self.answer(response, |r| issues::status(&r.body))?
            .fresh()
            .ok_or(Error::Unreadable("issue status"))
    }

    fn issue_timeline(
        &self,
        repo: &Repo,
        number: u64,
        page: u32,
    ) -> Result<Page<TimelinePage>, Error> {
        valid_number(number)?;
        if !(1..=MAX_PAGE).contains(&page) {
            return Err(Error::Invalid("page out of range"));
        }
        let request = Request::new(repo.path(&format!("issues/{number}/timeline")), JSON)
            .query("per_page", PER_PAGE)
            .query("page", &page.to_string());
        self.fetch(request, |r| {
            wire::timeline(&r.body).map(|page| TimelinePage {
                last: r.last_page(),
                ..page
            })
        })
    }

    fn issue_edits(&self, repo: &Repo, number: u64) -> Result<Page<EditHistory>, Error> {
        valid_number(number)?;
        let request = GraphQl::issue_edits(repo.owner(), repo.name(), number);
        if !request.read_only() {
            return Err(Error::Invalid("the query is not read-only"));
        }
        let response = self.transport.graphql(&request)?;
        self.answer(response, |r| wire::edits(&r.body))
    }

    fn default_branch_ci(
        &self,
        repo: &Repo,
        etag: Option<&Etag>,
    ) -> Result<Page<CheckSummary>, Error> {
        self.checks(Request::new(repo.path("commits/HEAD/check-runs"), JSON).etag(etag))
    }
}
