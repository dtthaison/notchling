use crate::bots_broker::{Broker, BrokerError};
use crate::contract;
use notchling_engine::bots::personal::gateway::{self, Upstream};
use notchling_engine::bots::personal::secrets::Initiator;
use notchling_local_api::{ops, ApiError, Caller, ErrorCode};
use serde_json::{json, Value};
use std::io::{BufRead, Write};
use std::time::Duration;

pub const MAX_RUNS: usize = 32;
pub const NOT_A_BOT_RUN: &str = "not_a_bot_run";
pub const GATEWAY_TIMEOUT: Duration = Duration::from_secs(90);
pub const BRAIN_UNSUPPORTED: &str = "connector_brain_unsupported";
pub use notchling_engine::bots::personal::gateway::GATEWAY_TOOL;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TurnMark {
    pub initiator: Initiator,
    pub confined: bool,
    pub brain: Option<u32>,
}

impl Default for TurnMark {
    fn default() -> TurnMark {
        TurnMark {
            initiator: Initiator::Routine,
            confined: false,
            brain: None,
        }
    }
}

pub fn bot_of_home(home: &std::path::Path) -> Option<(String, String)> {
    let bot = home.file_name()?.to_str()?.to_string();
    let organization = home.parent()?.file_name()?.to_str()?.to_string();
    Some((organization, bot))
}

fn not_a_bot_run() -> ApiError {
    ApiError::new(
        ErrorCode::Forbidden,
        "Only a bot's own run can use its connectors.",
    )
    .with_reason(NOT_A_BOT_RUN)
}

impl Broker {
    pub fn begin_turn(&self, home: &std::path::Path, owner: bool, tool: &str, resumed: bool) {
        let Some(key) = bot_of_home(home) else {
            return;
        };
        let mark = TurnMark {
            initiator: if owner {
                Initiator::Owner
            } else {
                Initiator::Routine
            },
            confined: tool == GATEWAY_TOOL,
            brain: None,
        };
        if !resumed {
            let mut carried = self.carried.lock().unwrap_or_else(|e| e.into_inner());
            carried.remove(&key);
        }
        let mut turns = self.turns.lock().unwrap_or_else(|e| e.into_inner());
        turns.insert(key, mark);
    }

    pub fn brain_started(&self, home: &std::path::Path, pid: u32) {
        let Some(key) = bot_of_home(home) else {
            return;
        };
        let mut turns = self.turns.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(mark) = turns.get_mut(&key) {
            mark.brain = Some(pid);
        }
    }

    pub fn end_turn(&self, home: &std::path::Path) {
        let Some((organization, bot)) = bot_of_home(home) else {
            return;
        };
        let mut turns = self.turns.lock().unwrap_or_else(|e| e.into_inner());
        turns.remove(&(organization.clone(), bot.clone()));
        drop(turns);
        self.drop_gate(&organization, &bot);
        let mut runs = self.runs.lock().unwrap_or_else(|e| e.into_inner());
        let mine: Vec<u32> = runs
            .iter()
            .filter(|(_, c)| c.organization == organization && c.bot == bot)
            .map(|(pid, _)| *pid)
            .collect();
        let tainted = mine
            .iter()
            .filter_map(|pid| runs.remove(pid))
            .any(|c| c.marks.tainted);
        drop(runs);
        if tainted {
            let mut carried = self.carried.lock().unwrap_or_else(|e| e.into_inner());
            carried.insert((organization, bot));
        }
    }

    pub fn turn_of(&self, organization: &str, bot: &str) -> Option<TurnMark> {
        let turns = self.turns.lock().unwrap_or_else(|e| e.into_inner());
        turns
            .get(&(organization.to_string(), bot.to_string()))
            .copied()
    }

    pub fn carried_taint(&self, organization: &str, bot: &str) -> bool {
        let carried = self.carried.lock().unwrap_or_else(|e| e.into_inner());
        carried.contains(&(organization.to_string(), bot.to_string()))
    }

    pub fn granted_of(&self, organization: &str, bot: &str) -> Vec<String> {
        let mut granted: Vec<String> = self
            .read_book()
            .rules
            .iter()
            .filter(|r| r.organization == organization && r.bot == bot)
            .map(|r| match &r.tool {
                Some(tool) => format!("{}.{tool}", r.connector),
                None => r.connector.clone(),
            })
            .collect();
        granted.sort();
        granted.dedup();
        granted
    }

    pub fn gateway_call(
        &self,
        pid: u32,
        organization: &str,
        bot: &str,
        connector: &str,
        tool: &str,
        arguments: Value,
    ) -> Result<Value, BrokerError> {
        self.settle_own(organization, bot);
        let turn = self.turn_of(organization, bot).ok_or(BrokerError {
            code: NOT_A_BOT_RUN,
        })?;
        if !turn.confined {
            return Err(BrokerError {
                code: BRAIN_UNSUPPORTED,
            });
        }
        let granted = self.granted_of(organization, bot);
        let mut runs = self.runs.lock().unwrap_or_else(|e| e.into_inner());
        let fresh = runs.get(&pid).is_none_or(|c| {
            c.organization != organization || c.bot != bot || c.initiator != turn.initiator
        });
        if fresh {
            if runs.len() >= MAX_RUNS {
                if let Some(old) = runs.iter().min_by_key(|(_, c)| c.opened).map(|(p, _)| *p) {
                    runs.remove(&old);
                }
            }
            let run = format!("gateway-{pid}");
            let ctx = self.open_run(&run, organization, bot, turn.initiator, granted.clone());
            runs.insert(pid, ctx);
        }
        let ctx = runs.get_mut(&pid).ok_or(BrokerError {
            code: NOT_A_BOT_RUN,
        })?;
        ctx.granted = granted;
        let before = ctx.hits.clone();
        let out = self.call(ctx, connector, tool, arguments);
        let fresh: Vec<String> = ctx.hits.difference(&before).cloned().collect();
        drop(runs);
        if !fresh.is_empty() {
            self.tell_leaks(bot, connector, &fresh);
        }
        out
    }

    pub fn gateway_run(&self, pid: u32) -> Option<(bool, Vec<String>)> {
        let runs = self.runs.lock().unwrap_or_else(|e| e.into_inner());
        runs.get(&pid)
            .map(|c| (c.marks.tainted, c.hits.iter().cloned().collect()))
    }
}

pub fn tools_op(broker: &Broker, caller: &Caller) -> Result<Value, ApiError> {
    let (organization, bot) = crate::bots_fence::bot_of(caller).ok_or_else(not_a_bot_run)?;
    Ok(json!({"tools": gateway::tools_for(&broker.granted_of(&organization, &bot))}))
}

pub fn call_op(broker: &Broker, caller: &Caller, args: &Value) -> Result<Value, ApiError> {
    let (organization, bot) = crate::bots_fence::bot_of(caller).ok_or_else(not_a_bot_run)?;
    let pid = caller.pid.ok_or_else(not_a_bot_run)?;
    let brain = broker
        .turn_of(&organization, &bot)
        .and_then(|t| t.brain)
        .ok_or_else(not_a_bot_run)?;
    if !crate::bots_fence::descends_from(pid, brain) {
        return Err(not_a_bot_run());
    }
    let connector = args["connector"].as_str().unwrap_or("");
    let tool = args["tool"].as_str().unwrap_or("");
    let arguments = args.get("arguments").cloned().unwrap_or(json!({}));
    broker
        .gateway_call(pid, &organization, &bot, connector, tool, arguments)
        .map(|result| json!({"result": result}))
        .map_err(|e| {
            ApiError::new(ErrorCode::Forbidden, "The connector call was refused.")
                .with_reason(e.code)
        })
}

struct Daemon;

impl Daemon {
    fn ask(&self, op: &str, args: Value) -> Result<Value, String> {
        let mut client = contract::connect(None).map_err(|f| f.code)?;
        client.set_timeout(GATEWAY_TIMEOUT);
        contract::call(&mut client, op, args).map_err(|f| {
            if f.reason.is_empty() {
                f.code
            } else {
                f.reason
            }
        })
    }
}

impl Upstream for Daemon {
    fn tools(&self) -> Result<Vec<Value>, String> {
        let reply = self.ask(ops::BOTS_CONNECTOR_TOOLS, json!({}))?;
        Ok(reply["tools"].as_array().cloned().unwrap_or_default())
    }

    fn call(&self, connector: &str, tool: &str, arguments: &Value) -> Result<Value, String> {
        let args = json!({"connector": connector, "tool": tool, "arguments": arguments});
        let reply = self.ask(ops::BOTS_CONNECTOR_CALL, args)?;
        Ok(reply["result"].clone())
    }
}

pub fn serve_lines(input: impl BufRead, mut output: impl Write, up: &dyn Upstream) -> i32 {
    for line in input.lines() {
        let Ok(line) = line else {
            break;
        };
        if line.trim().is_empty() {
            continue;
        }
        if let Some(answer) = gateway::reply(&line, up) {
            if writeln!(output, "{answer}")
                .and_then(|_| output.flush())
                .is_err()
            {
                break;
            }
        }
    }
    0
}

pub fn serve() -> i32 {
    let stdin = std::io::stdin();
    serve_lines(stdin.lock(), std::io::stdout().lock(), &Daemon)
}
