use std::sync::Arc;

use notchling_engine::bots::personal::reach::{
    self, check_pin, load_pin, pin_path, place, Pin, Place,
};
use notchling_engine::bots::personal::turns::Spawner;
use notchling_engine::bots::personal::BotHome;
use notchling_engine::consent::BotChangeAction;
use notchling_local_api::{ops, ApiError, Caller, OpSpec, Tier};
use serde_json::{json, Value};

use super::PersonalOps;
use crate::bots_ops::{bad, refuse};
use crate::bots_reach::{Homecoming, Reach};
use crate::setup_cards::shown;

const PIN_USAGE: &str =
    "bots.pin takes {\"bot\": text, \"node\": text or null, \"organization\": text?}";

pub(super) fn spec(op: &str) -> Option<OpSpec> {
    match op {
        ops::BOTS_MACHINE => Some(OpSpec::AGENT_READ),
        ops::BOTS_PIN => Some(OpSpec::AGENT_ACTS),
        _ => None,
    }
}

fn pin_refused(reason: &'static str) -> ApiError {
    let text = match reason {
        "this_mac" => "That is this Mac. Unpin the bot to run it here.",
        "not_marked" => "That machine is not marked to run models for bots.",
        _ => "There is no such machine in this organization's cluster.",
    };
    refuse(text, reason)
}

impl PersonalOps {
    pub(crate) fn bind_reach(&self, reach: Arc<dyn Reach>) {
        let _ = self.reach.set(reach);
    }

    pub(super) fn place_of(&self, home: &BotHome) -> Place {
        let pin = load_pin(&pin_path(&self.data, home.organization(), home.bot()));
        let members = match (pin.as_ref(), self.reach.get()) {
            (Some(_), Some(reach)) => reach.members(home.organization()),
            _ => Vec::new(),
        };
        place(pin.as_ref(), &members)
    }

    pub(super) fn spawner_for(&self, home: &BotHome) -> (Arc<dyn Spawner>, Option<Homecoming>) {
        let placed = self.place_of(home);
        match (placed.node, self.reach.get()) {
            (Some(node), Some(reach)) => (
                reach.spawner(home.organization(), &node),
                Some(Homecoming {
                    reach: reach.clone(),
                    data: self.data.clone(),
                    node,
                }),
            ),
            _ => (self.spawner(), None),
        }
    }

    pub(super) fn call_reach(
        &self,
        caller: &Caller,
        op: &str,
        args: &Value,
    ) -> Result<Value, ApiError> {
        match op {
            ops::BOTS_MACHINE => {
                let (home, _) = self.open(caller, args)?;
                Ok(
                    json!({"bot": home.bot(), "organization": home.organization(),
                    "place": self.place_of(&home)}),
                )
            }
            ops::BOTS_PIN => self.pin(caller, args),
            _ => Err(bad("unknown op")),
        }
    }

    fn pin(&self, caller: &Caller, args: &Value) -> Result<Value, ApiError> {
        let (home, _) = self.open(caller, args)?;
        let node = match args.get("node") {
            None => return Err(bad(PIN_USAGE)),
            Some(Value::Null) => None,
            Some(v) => Some(
                v.as_str()
                    .filter(|n| !n.is_empty() && n.len() <= 128)
                    .ok_or_else(|| bad(PIN_USAGE))?,
            ),
        };
        let path = pin_path(&self.data, home.organization(), home.bot());
        let Some(node) = node else {
            reach::save_pin(&path, None).map_err(|e| ApiError::internal(e.to_string()))?;
            return Ok(json!({"bot": home.bot(), "pinned": null, "place": self.place_of(&home)}));
        };
        let members = self
            .reach
            .get()
            .map(|r| r.members(home.organization()))
            .unwrap_or_default();
        check_pin(node, &members).map_err(pin_refused)?;
        if caller.tier != Tier::App {
            self.switch.check()?;
            let apply = json!({"op": ops::BOTS_PIN, "args": {
                "bot": home.bot(), "organization": home.organization(), "node": node}});
            let row = self.card(
                caller,
                args,
                BotChangeAction::MachinePin,
                (home.organization(), home.bot()),
                apply.clone(),
                apply,
                node,
            )?;
            return Ok(json!({"applied": false, "card": shown(self.consent()?, &row)}));
        }
        let pin = Pin {
            node: node.to_string(),
            set_ms: (self.now)(),
        };
        reach::save_pin(&path, Some(&pin)).map_err(|e| ApiError::internal(e.to_string()))?;
        Ok(json!({"bot": home.bot(), "pinned": node, "place": self.place_of(&home)}))
    }
}
