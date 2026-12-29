use serde_json::{json, Value};

use crate::contract::session_start::{
    text_at, Asks, FolderTrust, Models, Network, Part, Ready, Start, StartError, StartHost,
    Started, Starter, Takes,
};

const SEND: &str = "codex.send";

pub struct CodexStart;

fn args_of(start: &Start, how: &str) -> Value {
    let mut args = json!({"draft_folder": start.folder, "text": start.message});
    for (key, value) in [
        ("model", &start.model),
        ("effort", &start.effort),
        ("account", &start.account),
    ] {
        if let Some(value) = value {
            args[key] = json!(value);
        }
    }
    args[how] = json!(true);
    args
}

impl Starter for CodexStart {
    fn takes(&self, part: Part) -> Takes {
        match part {
            Part::Message => {
                Takes::Needs("A Codex session starts with its first message. Give one.")
            }
            Part::Model | Part::Effort | Part::Account => Takes::May,
            Part::Mode => Takes::No("Codex sessions take a model and an effort, not a mode."),
            Part::Endpoint => {
                Takes::No("Codex sessions take a model and an effort, not an endpoint.")
            }
            Part::Terminal => Takes::No("Only a Notchling Agent session takes terminal."),
        }
    }

    fn models(&self) -> Models {
        Models::Listed
    }

    fn folder_trust(&self) -> FolderTrust {
        FolderTrust::NotAsked
    }

    fn starts_slowly(&self) -> bool {
        true
    }

    fn asks(&self, _start: &Start) -> Asks {
        Asks::Never
    }

    fn check(&self, start: &Start, host: &dyn StartHost) -> Result<Ready, StartError> {
        let said = host.run(SEND, &args_of(start, "check"))?;
        let network = if said["network"] == json!(false) {
            Network::Closed
        } else {
            Network::Open
        };
        Ok(Ready { network })
    }

    fn start(&self, start: &Start, host: &dyn StartHost) -> Result<Started, StartError> {
        let started = host.run(SEND, &args_of(start, "wait"))?;
        Ok(Started {
            session: Some(text_at(&started, "id")?),
            message_queued: true,
        })
    }
}
