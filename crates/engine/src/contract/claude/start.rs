use serde_json::json;

use crate::contract::session_start::{
    text_at, Asks, FolderTrust, Models, Network, Part, Ready, Start, StartError, StartHost,
    Started, Starter, Takes,
};

const NEW: &str = "session.new";
const TRUST: &str = "folder.trust";
const SEND: &str = "session.send";

pub struct ClaudeStart;

impl Starter for ClaudeStart {
    fn takes(&self, part: Part) -> Takes {
        match part {
            Part::Message | Part::Model => Takes::May,
            Part::Effort => Takes::No("Claude Code sessions take a model, not an effort."),
            Part::Mode => Takes::No("Claude Code sessions take a model, not a mode."),
            Part::Endpoint => Takes::No("Claude Code sessions take a model, not an endpoint."),
            Part::Terminal => Takes::No("Only a Notchling Agent session takes terminal."),
            Part::Account => Takes::No("Claude Code sessions don't take an account on start."),
        }
    }

    fn models(&self) -> Models {
        Models::Aliases
    }

    fn folder_trust(&self) -> FolderTrust {
        FolderTrust::GivenOnYes
    }

    fn starts_slowly(&self) -> bool {
        false
    }

    fn asks(&self, _start: &Start) -> Asks {
        Asks::BeforeActing
    }

    fn check(&self, _start: &Start, _host: &dyn StartHost) -> Result<Ready, StartError> {
        Ok(Ready {
            network: Network::Open,
        })
    }

    fn start(&self, start: &Start, host: &dyn StartHost) -> Result<Started, StartError> {
        let mut args = json!({"folder": start.folder});
        if let Some(model) = &start.model {
            args["flags"] = json!(["--model", model]);
        }
        let mut started = host.run(NEW, &args);
        if started.is_err() && start.trusts {
            host.run(TRUST, &json!({"folder": start.folder}))?;
            started = host.run(NEW, &args);
        }
        let id = text_at(&started?, "jobId")?;
        let message_queued = match &start.message {
            Some(text) => host.run(SEND, &json!({"id": id, "text": text})).is_ok(),
            None => true,
        };
        Ok(Started {
            session: Some(id),
            message_queued,
        })
    }
}
