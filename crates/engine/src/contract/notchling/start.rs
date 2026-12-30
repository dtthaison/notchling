use serde_json::json;

use crate::contract::session_start::{
    text_at, Asks, FolderTrust, Models, Network, Part, Ready, Start, StartError, StartHost,
    Started, Starter, Takes,
};

const NEW: &str = "session.new";
const OPTION: &str = "agent.set_option";
const SEND: &str = "session.send";
const STOP: &str = "session.stop";
const PLAN: &str = "plan";
const AUTO: &str = "auto";
const EFFORTS: [&str; 4] = ["low", "medium", "high", "off"];
const EFFORT_USAGE: &str = "A Notchling Agent session takes the effort low, medium, high or off.";
const IN_TERMINAL: &str =
    "A session in a terminal takes its first message and its effort there, not from here.";

pub const USAGE: &str = "A Notchling Agent session takes {\"tool\": \"agent\", \"folder\": \"/absolute/path\", \"endpoint\": a saved endpoint's name, \"model\": text, \"mode\": \"plan\"|\"ask\"|\"edits\"}";

pub struct NotchlingStart;

impl Starter for NotchlingStart {
    fn takes(&self, part: Part) -> Takes {
        match part {
            Part::Model => Takes::Needs(USAGE),
            Part::Message | Part::Effort | Part::Mode | Part::Endpoint | Part::Terminal => {
                Takes::May
            }
            Part::Account => Takes::No("Notchling Agent sessions don't take an account on start."),
        }
    }

    fn models(&self) -> Models {
        Models::OfEndpoint
    }

    fn folder_trust(&self) -> FolderTrust {
        FolderTrust::Told
    }

    fn starts_slowly(&self) -> bool {
        false
    }

    fn asks(&self, start: &Start) -> Asks {
        match start.mode.as_deref() {
            Some(AUTO) => Asks::ReviewerDecides,
            _ => Asks::BeforeActing,
        }
    }

    fn check(&self, start: &Start, _host: &dyn StartHost) -> Result<Ready, StartError> {
        if start.terminal && (start.message.is_some() || start.effort.is_some()) {
            return Err(StartError::Usage(IN_TERMINAL));
        }
        match start.effort.as_deref() {
            Some(effort) if !EFFORTS.contains(&effort) => Err(StartError::Usage(EFFORT_USAGE)),
            _ => Ok(Ready {
                network: match start.mode.as_deref() {
                    Some(PLAN) => Network::ReadsWhenAllowed,
                    _ => Network::WhenAllowed,
                },
            }),
        }
    }

    fn start(&self, start: &Start, host: &dyn StartHost) -> Result<Started, StartError> {
        let mut args = json!({
            "folder": start.folder, "tool": "notchling", "endpoint": start.endpoint,
            "model": start.model, "mode": start.mode,
        });
        if start.terminal {
            args["terminal"] = json!(true);
        }
        let started = host.run(NEW, &args)?;
        if start.terminal {
            return Ok(Started {
                session: None,
                message_queued: true,
            });
        }
        let id = text_at(&started, "session")?;
        if let Some(effort) = &start.effort {
            let picked = json!({"id": id, "config": "effort", "value": effort});
            if let Err(refused) = host.run(OPTION, &picked) {
                let _ = host.run(STOP, &json!({"id": id}));
                return Err(refused);
            }
        }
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
