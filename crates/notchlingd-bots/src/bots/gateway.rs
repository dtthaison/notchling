use crate::bots_broker::{Broker, BrokerError, RunCtx};
use crate::contract;
use notchling_local_api::{ops, ApiError, Caller, ErrorCode};
use notchling_work::bots::personal::gateway::{self, Upstream};
use notchling_work::bots::personal::secrets::Initiator;
use notchling_work::bots::personal::taint::RunMarks;
use serde_json::{json, Value};
use std::io::{BufRead, Write};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

pub const MAX_RUNS: usize = 32;
pub const NOT_A_BOT_RUN: &str = "not_a_bot_run";
pub const GATEWAY_TIMEOUT: Duration = Duration::from_secs(90);
pub const BRAIN_UNSUPPORTED: &str = "connector_brain_unsupported";
pub use notchling_work::bots::personal::gateway::GATEWAY_TOOL;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TurnMark {
    pub initiator: Initiator,
    pub confined: bool,
    pub brain: Option<u32>,
    pub marks: RunMarks,
    pub fresh: bool,
}

impl Default for TurnMark {
    fn default() -> TurnMark {
        TurnMark {
            initiator: Initiator::Routine,
            confined: false,
            brain: None,
            marks: RunMarks::default(),
            fresh: false,
        }
    }
}

fn merged(a: RunMarks, b: RunMarks) -> RunMarks {
    RunMarks {
        private: a.private || b.private,
        tainted: a.tainted || b.tainted,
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
            marks: RunMarks::default(),
            fresh: !resumed,
        };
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

    pub fn end_turn(&self, home: &std::path::Path, opened: bool) {
        let Some((organization, bot)) = bot_of_home(home) else {
            return;
        };
        let key = (organization.clone(), bot.clone());
        let mut turns = self.turns.lock().unwrap_or_else(|e| e.into_inner());
        let ended = turns.remove(&key);
        self.drop_gate(&organization, &bot);
        if ended.is_some_and(|t| t.fresh && opened && !t.marks.tainted) {
            self.forget_taint(&organization, &bot);
        }
        drop(turns);
        let mut runs = self.runs.lock().unwrap_or_else(|e| e.into_inner());
        runs.retain(|_, run| run.organization != organization || run.bot != bot);
    }

    pub(crate) fn turn_marks(&self, organization: &str, bot: &str) -> RunMarks {
        let turn = self.turn_of(organization, bot).unwrap_or_default();
        self.marks_in(&turn, organization, bot)
    }

    fn marks_in(&self, turn: &TurnMark, organization: &str, bot: &str) -> RunMarks {
        let carried = !turn.fresh && self.carried_taint(organization, bot);
        RunMarks {
            tainted: turn.marks.tainted || carried,
            ..turn.marks
        }
    }

    fn keep_marks(&self, organization: &str, bot: &str, marks: RunMarks) {
        let key = (organization.to_string(), bot.to_string());
        let mut turns = self.turns.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(turn) = turns.get_mut(&key) {
            turn.marks = merged(turn.marks, marks);
            let gate = self.marks_in(turn, organization, bot);
            self.write_gate(organization, bot, gate);
        }
        drop(turns);
        if marks.tainted {
            self.keep_taint(organization, bot);
        }
    }

    fn taint_path(&self, organization: &str, bot: &str) -> Option<PathBuf> {
        let bots = self.book_path().parent()?;
        Some(bots.join("tainted").join(organization).join(bot))
    }

    fn keep_taint(&self, organization: &str, bot: &str) {
        let mut carried = self.carried.lock().unwrap_or_else(|e| e.into_inner());
        carried.insert((organization.to_string(), bot.to_string()));
        drop(carried);
        let Some(path) = self.taint_path(organization, bot) else {
            return;
        };
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let _ = std::fs::write(path, "");
    }

    fn forget_taint(&self, organization: &str, bot: &str) {
        let mut carried = self.carried.lock().unwrap_or_else(|e| e.into_inner());
        carried.remove(&(organization.to_string(), bot.to_string()));
        drop(carried);
        if let Some(path) = self.taint_path(organization, bot) {
            let _ = std::fs::remove_file(path);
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
        if carried.contains(&(organization.to_string(), bot.to_string())) {
            return true;
        }
        drop(carried);
        self.taint_path(organization, bot)
            .is_some_and(|path| path.try_exists().unwrap_or(true))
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
        let run = self.run_for(pid, organization, bot, turn.initiator, &granted);
        let mut ctx = run.ctx.lock().unwrap_or_else(|e| e.into_inner());
        ctx.granted = granted;
        ctx.marks = merged(ctx.marks, self.turn_marks(organization, bot));
        let before = ctx.hits.clone();
        let out = self.call(&mut ctx, connector, tool, arguments);
        let fresh: Vec<String> = ctx.hits.difference(&before).cloned().collect();
        let marks = ctx.marks;
        drop(ctx);
        self.keep_marks(organization, bot, marks);
        if !fresh.is_empty() {
            self.tell_leaks(bot, connector, &fresh);
        }
        out
    }

    fn run_for(
        &self,
        pid: u32,
        organization: &str,
        bot: &str,
        initiator: Initiator,
        granted: &[String],
    ) -> Arc<GatewayRun> {
        let same = |r: &GatewayRun| {
            r.organization == organization && r.bot == bot && r.initiator == initiator
        };
        {
            let runs = self.runs.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(run) = runs.get(&pid).filter(|r| same(r)) {
                return run.clone();
            }
        }
        let ctx = self.open_run(
            &format!("gateway-{pid}"),
            organization,
            bot,
            initiator,
            granted.to_vec(),
        );
        let opened = Arc::new(GatewayRun {
            organization: organization.to_string(),
            bot: bot.to_string(),
            initiator,
            opened: ctx.opened,
            ctx: Mutex::new(ctx),
        });
        let mut runs = self.runs.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(run) = runs.get(&pid).filter(|r| same(r)) {
            return run.clone();
        }
        runs.remove(&pid);
        if runs.len() >= MAX_RUNS {
            if let Some(old) = runs.iter().min_by_key(|(_, r)| r.opened).map(|(p, _)| *p) {
                runs.remove(&old);
            }
        }
        runs.insert(pid, opened.clone());
        opened
    }
}

pub struct GatewayRun {
    pub organization: String,
    pub bot: String,
    pub initiator: Initiator,
    pub opened: u64,
    pub ctx: Mutex<RunCtx>,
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

#[cfg(all(test, unix))]
#[path = "gateway_tests.rs"]
mod tests;
