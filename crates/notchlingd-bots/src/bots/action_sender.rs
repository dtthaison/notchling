use std::sync::Arc;

use notchling_engine::bridge::net::crypto::sha256_hex;
use notchling_work::bots::personal::action_ledger::Sender;
use notchling_work::bots::personal::actions::{self, Action};
use notchling_work::bots::personal::secrets::Initiator;
use notchling_work::bots::personal::taint::RunMarks;
use serde_json::Value;

use crate::bots_broker::Broker;

pub const RECEIPT_CHARS: usize = 16;

pub struct BrokerSender {
    pub broker: Arc<Broker>,
    pub organization: String,
    pub bot: String,
}

pub fn split_tool(tool: &str) -> Option<(&str, &str)> {
    tool.split_once('.')
        .filter(|(c, t)| !c.is_empty() && !t.is_empty())
}

pub fn arguments_of(a: &Action) -> Value {
    let mut v = serde_json::to_value(&a.payload).unwrap_or(Value::Null);
    if let Some(o) = v.as_object_mut() {
        o.remove("kind");
    }
    v
}

pub fn initiator_of(i: actions::Initiator) -> Initiator {
    match i {
        actions::Initiator::Owner => Initiator::Owner,
        actions::Initiator::Routine => Initiator::Routine,
        actions::Initiator::Agent | actions::Initiator::Child => Initiator::Agent,
        actions::Initiator::Outside => Initiator::Event,
    }
}

impl Sender for BrokerSender {
    fn send(&self, a: &Action) -> Result<String, String> {
        let (connector, tool) =
            split_tool(&a.tool).ok_or_else(|| "unknown_connector".to_string())?;
        let granted = self.broker.granted_of(&self.organization, &self.bot);
        let mut ctx = self.broker.open_run(
            &a.run,
            &self.organization,
            &self.bot,
            initiator_of(a.initiator),
            granted,
        );
        ctx.marks = ctx.marks.and(RunMarks {
            private: a.private,
            tainted: a.tainted,
        });
        ctx.approved = a.decided_at.is_some() || a.grant.is_some();
        let answer = self
            .broker
            .call(&mut ctx, connector, tool, arguments_of(a))
            .map_err(|e| e.code.to_string())?;
        let receipt = sha256_hex(answer.to_string().as_bytes());
        Ok(receipt.chars().take(RECEIPT_CHARS).collect())
    }
}
