use super::api::Api;
use super::http::{parse_gh_output, Request, Response, Transport};
use super::types::Error;
use crate::machines::process::ProcessRunner;
use crate::machines::runner::{Call, Runner, NOT_FOUND, REFUSED, TIMED_OUT};
use std::sync::Arc;
use std::time::Duration;

pub const ENV_PATH: &str = "/usr/bin/env";
pub const API_VERSION: &str = "2022-11-28";
pub const DEFAULT_TIMEOUT: Duration = Duration::from_secs(60);

pub struct GhTransport {
    runner: Arc<dyn Runner>,
    timeout: Duration,
    env: Vec<(String, String)>,
}

pub type GhCli = Api<GhTransport>;

impl GhTransport {
    pub fn new() -> GhTransport {
        GhTransport::with_runner(Arc::new(ProcessRunner))
    }

    pub fn with_runner(runner: Arc<dyn Runner>) -> GhTransport {
        GhTransport {
            runner,
            timeout: DEFAULT_TIMEOUT,
            env: vec![
                ("GH_PROMPT_DISABLED".into(), "1".into()),
                ("GH_NO_UPDATE_NOTIFIER".into(), "1".into()),
                ("NO_COLOR".into(), "1".into()),
            ],
        }
    }

    pub fn timeout(mut self, timeout: Duration) -> GhTransport {
        self.timeout = timeout;
        self
    }

    pub fn env(mut self, key: &str, value: &str) -> GhTransport {
        self.env.push((key.into(), value.into()));
        self
    }

    pub fn argv(request: &Request) -> Vec<String> {
        let mut argv: Vec<String> = [
            ENV_PATH,
            "gh",
            "api",
            "-i",
            "--method",
            "GET",
            "-H",
            &format!("Accept: {}", request.accept),
            "-H",
            &format!("X-GitHub-Api-Version: {API_VERSION}"),
        ]
        .iter()
        .map(|s| s.to_string())
        .collect();
        if let Some(etag) = &request.etag {
            argv.push("-H".into());
            argv.push(format!("If-None-Match: {}", etag.as_str()));
        }
        for (key, value) in &request.query {
            argv.push("-f".into());
            argv.push(format!("{key}={value}"));
        }
        argv.push(request.path.clone());
        argv
    }
}

impl Default for GhTransport {
    fn default() -> GhTransport {
        GhTransport::new()
    }
}

impl Transport for GhTransport {
    fn get(&self, request: &Request) -> Result<Response, Error> {
        if request.path.starts_with('-') || request.path.starts_with('/') {
            return Err(Error::Invalid("path"));
        }
        let mut call = Call::new(GhTransport::argv(request), self.timeout);
        call.env = self.env.clone();
        let result = self.runner.run(&call);
        match result.code {
            TIMED_OUT => return Err(Error::Timeout),
            NOT_FOUND => return Err(Error::Unavailable("gh not found")),
            REFUSED => return Err(Error::Unavailable("gh refused")),
            _ => {}
        }
        parse_gh_output(&result.out).ok_or(Error::Unavailable("no reply from gh"))
    }
}

impl GhCli {
    pub fn gh() -> GhCli {
        Api::new(GhTransport::new())
    }
}
