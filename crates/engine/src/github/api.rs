use super::http::{Request, Response, Transport, DIFF, JSON};
use super::model::{CheckSummary, Diff, Issue, Pull, PullFile};
use super::types::{Error, Etag, Page, Repo};
use super::wire;

const PER_PAGE: &str = "100";
const LABEL_MAX: usize = 50;

pub trait GitHub: Send + Sync {
    fn open_pulls(&self, repo: &Repo, etag: Option<&Etag>) -> Result<Page<Vec<Pull>>, Error>;
    fn pull_files(
        &self,
        repo: &Repo,
        number: u64,
        etag: Option<&Etag>,
    ) -> Result<Page<Vec<PullFile>>, Error>;
    fn pull_diff(&self, repo: &Repo, number: u64, etag: Option<&Etag>)
        -> Result<Page<Diff>, Error>;
    fn pull(&self, repo: &Repo, number: u64, etag: Option<&Etag>) -> Result<Page<Pull>, Error>;
    fn issue(&self, repo: &Repo, number: u64, etag: Option<&Etag>) -> Result<Page<Issue>, Error>;
    fn issues_with_label(
        &self,
        repo: &Repo,
        label: &str,
        etag: Option<&Etag>,
    ) -> Result<Page<Vec<Issue>>, Error>;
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

    fn fetch<V>(
        &self,
        request: Request,
        parse: impl FnOnce(&Response) -> Result<V, Error>,
    ) -> Result<Page<V>, Error> {
        let response = self.transport.get(&request)?;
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

    fn check_runs(
        &self,
        repo: &Repo,
        sha: &str,
        etag: Option<&Etag>,
    ) -> Result<Page<CheckSummary>, Error> {
        valid_sha(sha)?;
        self.checks(Request::new(repo.path(&format!("commits/{sha}/check-runs")), JSON).etag(etag))
    }

    fn default_branch_ci(
        &self,
        repo: &Repo,
        etag: Option<&Etag>,
    ) -> Result<Page<CheckSummary>, Error> {
        self.checks(Request::new(repo.path("commits/HEAD/check-runs"), JSON).etag(etag))
    }
}
