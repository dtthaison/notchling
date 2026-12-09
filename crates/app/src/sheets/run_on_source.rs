use notchling_locale as t;
use serde_json::Value;

use super::new_session::NewSession;
use super::run_on::Code;
use crate::acting::Request;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Source {
    Github,
    Git(String),
    Bundle,
    Refused(String),
}

impl Source {
    pub fn of_reply(reply: &Value) -> Source {
        let text = |key: &str| reply.get(key).and_then(Value::as_str).map(str::to_owned);
        match text("flow").as_deref() {
            Some("github") => Source::Github,
            Some("git") => Source::Git(text("host").or_else(|| text("remote")).unwrap_or_default()),
            Some("bundle") => Source::Bundle,
            _ => Source::Refused(text("why").unwrap_or_default()),
        }
    }

    pub fn line(&self) -> String {
        match self {
            Source::Github => t::cluster::code_source_github().to_owned(),
            Source::Git(host) => t::cluster::code_source_git(host),
            Source::Bundle => t::cluster::code_source_bundle().to_owned(),
            Source::Refused(why) => why.clone(),
        }
    }
}

impl NewSession {
    pub fn source_request(&self) -> Option<Request> {
        if !self.on_worker() || self.target.code != Code::Send {
            return None;
        }
        let folder = self.remote_folder()?;
        if self.run_on.source_of(&folder).is_some() {
            return None;
        }
        Some(Request::machines_remote(&folder))
    }

    pub fn set_source(&mut self, folder: &str, reply: &Value) {
        self.run_on.set_source(folder, Source::of_reply(reply));
    }

    pub fn source_line(&self) -> Option<String> {
        if !self.on_worker() || self.target.code != Code::Send {
            return None;
        }
        let folder = self.remote_folder()?;
        self.run_on.source_of(&folder).map(Source::line)
    }
}
