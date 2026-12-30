use super::api::Api;
use super::http::{parse_gh_output, GraphQl, Request, Response, Transport, DIFF};
use super::types::Error;
use notchling_engine::machines::process::ProcessRunner;
use notchling_engine::machines::runner::{
    Call, Channel, OutputSink, Runner, NOT_FOUND, REFUSED, TIMED_OUT,
};
use notchling_engine::machines::shell::{tool_path_in, TOOL_FOLDERS};
use std::sync::{Arc, Mutex};
use std::time::Duration;

pub use super::codes::{GH_NOT_FOUND, GH_SIGNED_OUT};
const GH_AUTH_EXIT: i32 = 4;
pub const API_VERSION: &str = "2022-11-28";
pub const DEFAULT_TIMEOUT: Duration = Duration::from_secs(60);

const HEAD_ROOM: usize = 65_536;

fn first_bytes(cap: usize) -> (Arc<OutputSink>, Arc<Mutex<String>>) {
    let kept = Arc::new(Mutex::new(String::new()));
    let into = kept.clone();
    let sink = Arc::new(move |channel: Channel, text: &str| {
        let mut held = into.lock().unwrap_or_else(|e| e.into_inner());
        if matches!(channel, Channel::Stdout) && held.len() <= cap {
            held.push_str(text);
        }
    });
    (sink, kept)
}

pub struct GhTransport {
    runner: Arc<dyn Runner>,
    folders: Vec<String>,
    timeout: Duration,
    env: Vec<(String, String)>,
}

pub type GhCli = Api<GhTransport>;

impl GhTransport {
    pub fn new() -> GhTransport {
        GhTransport::with_runner(Arc::new(ProcessRunner))
    }

    pub fn with_runner(runner: Arc<dyn Runner>) -> GhTransport {
        GhTransport::with_folders(runner, &TOOL_FOLDERS)
    }

    pub fn with_folders(runner: Arc<dyn Runner>, folders: &[&str]) -> GhTransport {
        GhTransport {
            runner,
            folders: folders.iter().map(|f| f.to_string()).collect(),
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

    fn gh(&self) -> String {
        let folders: Vec<&str> = self.folders.iter().map(String::as_str).collect();
        tool_path_in("gh", &folders)
    }

    pub fn argv(&self, request: &Request) -> Vec<String> {
        let mut argv: Vec<String> = [
            self.gh().as_str(),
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

    pub fn graphql_argv(&self, request: &GraphQl) -> Vec<String> {
        [
            self.gh().as_str(),
            "api",
            "graphql",
            "-i",
            "--method",
            "POST",
            "-H",
            &format!("X-GitHub-Api-Version: {API_VERSION}"),
            "-f",
            &format!("query={}", request.query),
            "-f",
            &format!("owner={}", request.owner),
            "-f",
            &format!("name={}", request.name),
            "-F",
            &format!("number={}", request.number),
        ]
        .iter()
        .map(|s| s.to_string())
        .collect()
    }

    fn call(&self, argv: Vec<String>) -> Result<Response, Error> {
        self.call_as(argv, None, None)
    }

    fn read(&self, request: &Request, token: Option<&str>) -> Result<Response, Error> {
        if request.path.starts_with('-') || request.path.starts_with('/') {
            return Err(Error::Invalid("path"));
        }
        let (response, failed) = self.exit_and_reply(self.argv(request), token, request.keep)?;
        let cut = failed && request.accept == DIFF && (200..300).contains(&response.status);
        if cut {
            return Err(Error::Unreadable("the diff broke off"));
        }
        Ok(response)
    }

    fn call_as(
        &self,
        argv: Vec<String>,
        token: Option<&str>,
        keep: Option<usize>,
    ) -> Result<Response, Error> {
        Ok(self.exit_and_reply(argv, token, keep)?.0)
    }

    fn exit_and_reply(
        &self,
        argv: Vec<String>,
        token: Option<&str>,
        keep: Option<usize>,
    ) -> Result<(Response, bool), Error> {
        let mut call = Call::new(argv, self.timeout);
        call.env = self.env.clone();
        if let Some(token) = token {
            call.env.push(("GH_TOKEN".into(), token.to_string()));
            call.env.push(("GH_HOST".into(), "github.com".into()));
        }
        let kept = keep.map(|bytes| {
            let (sink, kept) = first_bytes(bytes.saturating_add(HEAD_ROOM));
            call.on_output = Some(sink);
            kept
        });
        let mut result = self.runner.run(&call);
        if let Some(kept) = kept {
            let kept = std::mem::take(&mut *kept.lock().unwrap_or_else(|e| e.into_inner()));
            if !kept.is_empty() {
                result.out = kept;
            }
        }
        match result.code {
            TIMED_OUT => return Err(Error::Timeout),
            NOT_FOUND => return Err(Error::Unavailable(GH_NOT_FOUND)),
            REFUSED => return Err(Error::Unavailable("gh refused")),
            _ => {}
        }
        let response = parse_gh_output(&result.out).ok_or(Error::Unavailable(
            if result.code == GH_AUTH_EXIT {
                GH_SIGNED_OUT
            } else {
                "no reply from gh"
            },
        ))?;
        Ok((response, result.code != 0))
    }
}

impl Default for GhTransport {
    fn default() -> GhTransport {
        GhTransport::new()
    }
}

impl Transport for GhTransport {
    fn get(&self, request: &Request) -> Result<Response, Error> {
        self.read(request, None)
    }

    fn graphql(&self, request: &GraphQl) -> Result<Response, Error> {
        if !request.read_only() {
            return Err(Error::Invalid("the query is not read-only"));
        }
        self.call(self.graphql_argv(request))
    }
}

impl GhTransport {
    pub fn get_as(&self, request: &Request, token: Option<&str>) -> Result<Response, Error> {
        self.read(request, token)
    }

    pub fn graphql_as(&self, request: &GraphQl, token: Option<&str>) -> Result<Response, Error> {
        if !request.read_only() {
            return Err(Error::Invalid("the query is not read-only"));
        }
        self.call_as(self.graphql_argv(request), token, None)
    }
}

impl GhCli {
    pub fn gh() -> GhCli {
        Api::new(GhTransport::new())
    }
}
