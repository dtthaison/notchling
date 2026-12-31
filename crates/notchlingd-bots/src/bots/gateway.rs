use crate::bots_broker::{Broker, BrokerError, RunCtx};
use crate::contract;
use notchling_events::kinds::bots::GuardStep;
use notchling_local_api::{ops, ApiError, Caller, ErrorCode};
use notchling_work::bots::personal::gateway::{self, Upstream};
use notchling_work::bots::personal::secrets::Initiator;
use notchling_work::bots::personal::session_marks::SessionMarks;
use notchling_work::bots::personal::taint::{RunMarks, GUARD_NO_TOOL, GUARD_UNSAVED};
use notchling_work::bots::personal::turns::RunGuard;
use serde_json::{json, Value};
use std::io::{self, BufRead, Write};
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::Duration;

pub const MAX_RUNS: usize = 32;
pub const NOT_A_BOT_RUN: &str = "not_a_bot_run";
pub const GATEWAY_TIMEOUT: Duration = Duration::from_secs(90);
pub const BRAIN_UNSUPPORTED: &str = "connector_brain_unsupported";
pub use notchling_work::bots::personal::gateway::GATEWAY_TOOL;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TurnMark {
    pub token: u64,
    pub initiator: Initiator,
    pub confined: bool,
    pub brain: Option<u32>,
    pub marks: RunMarks,
    pub(crate) turn: Option<String>,
    pub(crate) resume: Option<String>,
}

#[derive(Clone, Copy, Debug)]
pub struct TurnStart<'a> {
    pub token: u64,
    pub owner: bool,
    pub tool: &'a str,
    pub resume: Option<&'a str>,
    pub guard: RunGuard<'a>,
}

pub fn bot_of_home(home: &Path) -> Option<(String, String)> {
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
    pub fn begin_turn(&self, home: &Path, start: TurnStart<'_>) -> Result<(), BrokerError> {
        let marks = start.guard.marks;
        let Some((organization, bot)) = bot_of_home(home) else {
            if marks.is_clean() {
                return Ok(());
            }
            return Err(self.guard_unsaved(GuardStep::StartRefused));
        };
        let mark = TurnMark {
            token: start.token,
            initiator: if start.owner {
                Initiator::Owner
            } else {
                Initiator::Routine
            },
            confined: start.tool == GATEWAY_TOOL,
            brain: None,
            marks,
            turn: start.guard.turn.map(String::from),
            resume: start.resume.map(String::from),
        };
        let mut turns = self.turns.lock().unwrap_or_else(|e| e.into_inner());
        if marks.is_clean() && !mark.confined {
            self.drop_gate(&organization, &bot);
        } else if self
            .write_gate(&organization, &bot, (&mark, marks))
            .and_then(|_| self.forget_web(&organization, &bot))
            .is_err()
        {
            drop(turns);
            return Err(self.guard_unsaved(GuardStep::StartRefused));
        }
        turns.insert((organization, bot), mark);
        Ok(())
    }

    pub fn brain_started(&self, home: &Path, token: u64, pid: u32) {
        let Some(key) = bot_of_home(home) else {
            return;
        };
        let mut turns = self.turns.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(mark) = turns.get_mut(&key).filter(|t| t.token == token) {
            mark.brain = Some(pid);
        }
    }

    pub fn end_turn(&self, home: &Path, token: u64) {
        let Some(key) = bot_of_home(home) else {
            return;
        };
        let mut turns = self.turns.lock().unwrap_or_else(|e| e.into_inner());
        if turns.get(&key).is_some_and(|t| t.token == token) {
            turns.remove(&key);
            self.drop_gate(&key.0, &key.1);
        }
        drop(turns);
        let mut runs = self.runs.lock().unwrap_or_else(|e| e.into_inner());
        runs.retain(|_, run| run.token != token || run.organization != key.0 || run.bot != key.1);
    }

    pub(crate) fn marks_read(&self, home: &Path, token: u64) -> RunMarks {
        bot_of_home(home)
            .and_then(|(organization, bot)| self.turn_of(&organization, &bot))
            .filter(|turn| turn.token == token)
            .map(|turn| turn.marks)
            .unwrap_or_default()
    }

    pub(crate) fn turn_marks(&self, organization: &str, bot: &str) -> RunMarks {
        self.turn_of(organization, bot)
            .map(|turn| turn.marks)
            .unwrap_or_default()
    }

    fn keep_marks(
        &self,
        organization: &str,
        bot: &str,
        token: u64,
        marks: RunMarks,
    ) -> Result<(), BrokerError> {
        let key = (organization.to_string(), bot.to_string());
        let mut turns = self.turns.lock().unwrap_or_else(|e| e.into_inner());
        let Some(turn) = turns.get_mut(&key).filter(|t| t.token == token) else {
            return Err(BrokerError::of(NOT_A_BOT_RUN));
        };
        let web = self.web_marks(organization, bot);
        let all = turn.marks.and(marks).and(web);
        if all == turn.marks {
            if !all.is_clean() {
                let _ = self.write_gate(organization, bot, (turn, all));
            }
            return Ok(());
        }
        let saved = self
            .save_marks(organization, bot, turn, all)
            .and_then(|_| self.write_gate(organization, bot, (turn, all)));
        if saved.is_err() {
            drop(turns);
            return Err(self.guard_unsaved(GuardStep::TextWithheld));
        }
        turn.marks = all;
        Ok(())
    }

    fn save_marks(
        &self,
        organization: &str,
        bot: &str,
        turn: &TurnMark,
        marks: RunMarks,
    ) -> io::Result<()> {
        let Some(id) = &turn.turn else {
            return Ok(());
        };
        let bots = self.book_path().parent().ok_or(io::ErrorKind::NotFound)?;
        SessionMarks::new(bots, organization, bot).start(id, turn.resume.as_deref(), marks)
    }

    pub(crate) fn text_given(
        &self,
        organization: &str,
        bot: &str,
        marks: RunMarks,
    ) -> Result<(), BrokerError> {
        if marks.is_clean() {
            return Ok(());
        }
        let Some(turn) = self.turn_of(organization, bot) else {
            return Err(self.guard_unsaved(GuardStep::TextWithheld));
        };
        if marks.private && !turn.confined {
            return Err(BrokerError::of(GUARD_NO_TOOL));
        }
        self.keep_marks(organization, bot, turn.token, marks)
    }

    pub fn turn_of(&self, organization: &str, bot: &str) -> Option<TurnMark> {
        let turns = self.turns.lock().unwrap_or_else(|e| e.into_inner());
        let mut turn = turns
            .get(&(organization.to_string(), bot.to_string()))
            .cloned()?;
        turn.marks = turn.marks.and(self.web_marks(organization, bot));
        Some(turn)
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
        let turn = self
            .turn_of(organization, bot)
            .ok_or(BrokerError::of(NOT_A_BOT_RUN))?;
        if !turn.confined {
            return Err(BrokerError::of(BRAIN_UNSUPPORTED));
        }
        let granted = self.granted_of(organization, bot);
        let run = self.run_for(pid, organization, bot, &turn, &granted);
        let mut ctx = run.ctx.lock().unwrap_or_else(|e| e.into_inner());
        ctx.granted = granted;
        let known = ctx.marks.and(self.turn_marks(organization, bot));
        ctx.marks = known;
        let before = ctx.hits.clone();
        let out = self
            .call(&mut ctx, connector, tool, arguments)
            .and_then(|text| {
                self.keep_marks(organization, bot, turn.token, ctx.marks)?;
                Ok(text)
            });
        if out.is_err() {
            ctx.marks = known;
        }
        let fresh: Vec<String> = ctx.hits.difference(&before).cloned().collect();
        drop(ctx);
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
        turn: &TurnMark,
        granted: &[String],
    ) -> Arc<GatewayRun> {
        let same = |r: &GatewayRun| {
            r.organization == organization && r.bot == bot && r.token == turn.token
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
            turn.initiator,
            granted.to_vec(),
        );
        let opened = Arc::new(GatewayRun {
            organization: organization.to_string(),
            bot: bot.to_string(),
            token: turn.token,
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
    pub token: u64,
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
        .map_err(|e| withheld(e.code))
}

pub(crate) fn withheld(code: &'static str) -> ApiError {
    let text = match code {
        GUARD_UNSAVED => notchling_locale::bots::assistant_guard_text_withheld(),
        _ => "The connector call was refused.",
    };
    ApiError::new(ErrorCode::Forbidden, text).with_reason(code)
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
