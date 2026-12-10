use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use notchling_engine::bots::personal::brain::{Choice, Hold};
use notchling_engine::bots::personal::turns::{BrainEvent, BrainRun, Spawner, TurnRequest};
use notchling_engine::delegate::quota;
use serde_json::Value;

pub const TURN_TIMEOUT_SECS: u64 = 1800;
pub const OUTPUT_WAIT_SECS: u64 = 10;
pub const LOST_SESSION: &str = "no conversation found";
pub const ACTIVE_ACCOUNT: &str = "active";

pub type Run = Arc<dyn Fn(&[String]) -> Result<String, String> + Send + Sync>;

pub struct DelegateBrain {
    run: Run,
}

impl DelegateBrain {
    pub fn new(run: Run) -> DelegateBrain {
        DelegateBrain { run }
    }
}

pub fn args_of(req: &TurnRequest<'_>, pick: &Choice) -> Vec<String> {
    let mut args: Vec<String> = vec!["delegate".into(), pick.tool.clone()];
    let mut pair = |flag: &str, value: &str| {
        if !value.is_empty() {
            args.push(flag.into());
            args.push(value.into());
        }
    };
    pair("--model", &pick.model);
    pair("--effort", &pick.effort);
    pair("--folder", &req.home.to_string_lossy());
    if pick.account != ACTIVE_ACCOUNT {
        pair("--account", &pick.account);
    }
    pair("--session", req.resume.unwrap_or(""));
    pair("--timeout", &TURN_TIMEOUT_SECS.to_string());
    args.push("--json".into());
    args.push("--".into());
    args.push(req.prompt.to_string());
    args
}

pub fn events_of(out: &str, resumed: bool, now_ms: i64) -> Vec<BrainEvent> {
    let Ok(v) = serde_json::from_str::<Value>(out.trim()) else {
        return vec![BrainEvent::Failed {
            reason: "brain_output".into(),
        }];
    };
    let mut events = Vec::new();
    let session = v["session"].as_str().map(str::to_string);
    let reply = v["reply"].as_str().unwrap_or("").to_string();
    let ok = v["ok"].as_bool() == Some(true);
    let error = v["error"].as_str().unwrap_or("").to_string();
    if session.is_some() || ok || !reply.is_empty() {
        events.push(BrainEvent::Accepted { session });
    }
    if let Some(t) = v["tokens"].as_u64() {
        events.push(BrainEvent::Usage { context_tokens: t });
    }
    if !reply.is_empty() {
        events.push(BrainEvent::Text(reply));
    }
    if ok {
        events.push(BrainEvent::Done);
        return events;
    }
    if let Some(hit) = quota::detect(&error) {
        let reset_at = hit.resets_in.map(|secs| now_ms + (secs * 1000.0) as i64);
        events.push(BrainEvent::Limit { reset_at });
        return events;
    }
    if resumed && error.to_lowercase().contains(LOST_SESSION) {
        events.push(BrainEvent::Lost);
        return events;
    }
    let reason = v["code"].as_str().unwrap_or("brain_failed").to_string();
    events.push(BrainEvent::Failed { reason });
    events
}

struct Events(std::vec::IntoIter<BrainEvent>);

impl BrainRun for Events {
    fn next(&mut self) -> Option<BrainEvent> {
        self.0.next()
    }
}

impl Spawner for DelegateBrain {
    fn start(&self, req: &TurnRequest<'_>) -> Result<Box<dyn BrainRun>, String> {
        let pick = req.pick.ok_or_else(|| "no_brain".to_string())?;
        let out = (self.run)(&args_of(req, pick))?;
        let now = crate::acting_ops::now_ms();
        Ok(Box::new(Events(
            events_of(&out, req.resume.is_some(), now).into_iter(),
        )))
    }
}

pub fn process_run(exe: PathBuf) -> Run {
    Arc::new(move |args: &[String]| run_process(&exe, args))
}

fn run_process(exe: &Path, args: &[String]) -> Result<String, String> {
    let mut child = std::process::Command::new(exe)
        .args(args)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::null())
        .spawn()
        .map_err(|e| e.to_string())?;
    let (tx, rx) = std::sync::mpsc::channel::<String>();
    if let Some(mut stdout) = child.stdout.take() {
        std::thread::spawn(move || {
            use std::io::Read;
            let mut out = String::new();
            let _ = stdout.read_to_string(&mut out);
            let _ = tx.send(out);
        });
    }
    let deadline = std::time::Instant::now() + Duration::from_secs(TURN_TIMEOUT_SECS + 60);
    loop {
        match child.try_wait() {
            Ok(Some(_)) => break,
            Ok(None) if std::time::Instant::now() >= deadline => {
                let _ = child.kill();
                let _ = child.wait();
                return Err("brain_timeout".into());
            }
            Ok(None) => std::thread::sleep(Duration::from_millis(200)),
            Err(e) => return Err(e.to_string()),
        }
    }
    Ok(rx
        .recv_timeout(Duration::from_secs(OUTPUT_WAIT_SECS))
        .unwrap_or_default())
}

pub fn choices_of(
    picks: &Value,
    claude: &[String],
    window: &dyn Fn(&str, &str) -> Option<u64>,
) -> Vec<Choice> {
    let mut out: Vec<Choice> = Vec::new();
    for p in picks["picks"].as_array().into_iter().flatten() {
        let tool = p["tool"].as_str().unwrap_or("").to_string();
        let model = p["model"].as_str().unwrap_or("").to_string();
        if tool.is_empty() || model.is_empty() {
            continue;
        }
        let effort = p["effort"].as_str().unwrap_or("").to_string();
        let first = p["account"].as_str().map(str::to_string);
        let accounts: Vec<String> = if tool == "claude" {
            let mut list: Vec<String> = first.iter().cloned().collect();
            list.extend(
                claude
                    .iter()
                    .filter(|a| Some(*a) != first.as_ref())
                    .cloned(),
            );
            list
        } else {
            vec![first.unwrap_or_else(|| ACTIVE_ACCOUNT.to_string())]
        };
        for account in accounts {
            let c = Choice {
                tool: tool.clone(),
                account,
                model: model.clone(),
                effort: effort.clone(),
                window: window(&tool, &model),
            };
            if !out.iter().any(|x| x.key() == c.key()) {
                out.push(c);
            }
        }
    }
    out
}

pub fn hold_of(tool: &str, account: &str, model: Option<&str>, expires_secs: f64) -> Hold {
    Hold {
        tool: tool.into(),
        account: account.into(),
        model: model.map(str::to_string),
        until: (expires_secs * 1000.0) as i64,
    }
}
