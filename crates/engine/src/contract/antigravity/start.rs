use serde_json::{json, Value};

use crate::contract::session_start::{
    text_at, Asks, FolderTrust, Models, Network, Part, Ready, Start, StartError, StartHost,
    Started, Starter, Takes,
};

const SEND: &str = "agy.send";

pub struct AntigravityStart;

fn args_of(start: &Start, how: &str) -> Value {
    let mut args = json!({"draft_folder": start.folder, "text": start.message});
    for (key, value) in [("model", &start.model), ("effort", &start.effort)] {
        if let Some(value) = value {
            args[key] = json!(value);
        }
    }
    args[how] = json!(true);
    args
}

impl Starter for AntigravityStart {
    fn takes(&self, part: Part) -> Takes {
        match part {
            Part::Message => {
                Takes::Needs("An Antigravity session starts with its first message. Give one.")
            }
            Part::Model | Part::Effort => Takes::May,
            Part::Mode => Takes::No("Antigravity sessions take a model and an effort, not a mode."),
            Part::Endpoint => {
                Takes::No("Antigravity sessions take a model and an effort, not an endpoint.")
            }
            Part::Terminal => Takes::No("Only a Notchling Agent session takes terminal."),
            Part::Account => Takes::No("Antigravity sessions don't take an account on start."),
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
        Asks::BeforeActing
    }

    fn check(&self, start: &Start, host: &dyn StartHost) -> Result<Ready, StartError> {
        host.run(SEND, &args_of(start, "check"))?;
        Ok(Ready {
            network: Network::Open,
        })
    }

    fn start(&self, start: &Start, host: &dyn StartHost) -> Result<Started, StartError> {
        let started = host.run(SEND, &args_of(start, "wait"))?;
        Ok(Started {
            session: Some(text_at(&started, "id")?),
            message_queued: true,
        })
    }
}
