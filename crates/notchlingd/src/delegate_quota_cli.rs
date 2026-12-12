use notchling_engine::delegate::options::Tool;
use notchling_engine::delegate::pool::{Pool, PoolAccount};
use notchling_engine::delegate::quota_switch::{AccountQuota, Progress, QuotaSwitch, Report};
use notchling_local_api::wire::ops::{DELEGATE_QUOTA, DELEGATE_QUOTA_STATUS};
use notchling_local_api::{Client, ClientKind};
use serde_json::{json, Value};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

const CALL: Duration = Duration::from_secs(1);
const POLL: Duration = Duration::from_millis(250);

pub(crate) struct SocketQuota {
    pub socket: PathBuf,
    pub codex_scope: String,
}

impl SocketQuota {
    fn connect(&self, deadline: Instant) -> Option<Client> {
        let timeout = remaining(deadline)?;
        Client::connect_with_timeout(
            &self.socket,
            ClientKind::Cli,
            env!("CARGO_PKG_VERSION"),
            timeout,
        )
        .ok()
    }

    fn args(&self, tool: Tool, mut args: Value) -> Value {
        args["tool"] = json!(tool.raw());
        if tool == Tool::Codex {
            args["scope"] = json!(self.codex_scope);
        }
        args
    }
}

impl QuotaSwitch for SocketQuota {
    fn current(&self, tool: Tool, deadline: Instant) -> Option<AccountQuota> {
        let mut client = self.connect(deadline)?;
        client.set_timeout(remaining(deadline)?);
        let reply = client
            .call(DELEGATE_QUOTA_STATUS, self.args(tool, json!({})))
            .ok()?;
        serde_json::from_value(reply).ok()
    }

    fn report(
        &self,
        tool: Tool,
        report: Report,
        deadline: Instant,
        stop: &AtomicBool,
        wait: bool,
    ) -> Progress {
        self.report_and_wait(tool, report, deadline, stop, wait)
            .unwrap_or(Progress::Ignored)
    }

    fn codex_home(&self, account: &str, finish: bool, deadline: Instant) -> bool {
        let Some(mut client) = self.connect(deadline) else {
            return false;
        };
        let left = deadline
            .saturating_duration_since(Instant::now())
            .min(Duration::from_secs(30));
        if left.is_zero() {
            return false;
        }
        client.set_timeout(left);
        let args = self.args(
            Tool::Codex,
            json!({
                "account": account, "codexHome": if finish { "finish" } else { "prepare" }
            }),
        );
        client
            .call(DELEGATE_QUOTA, args)
            .is_ok_and(|reply| reply["ok"] == true)
    }

    fn cleared(&self, tool: Tool, account: &str, model: &str, deadline: Instant) {
        let Some(mut client) = self.connect(deadline) else {
            return;
        };
        let Some(timeout) = remaining(deadline) else {
            return;
        };
        client.set_timeout(timeout);
        let args = self.args(
            tool,
            json!({"account": account, "model": model, "cleared": true}),
        );
        let _ = client.call(DELEGATE_QUOTA, args);
    }
}

impl Pool for SocketQuota {
    fn accounts(&self, tool: Tool, deadline: Instant) -> Vec<PoolAccount> {
        let Some(mut client) = self.connect(deadline) else {
            return Vec::new();
        };
        let Some(left) = remaining(deadline) else {
            return Vec::new();
        };
        client.set_timeout(left);
        client
            .call(
                DELEGATE_QUOTA_STATUS,
                self.args(tool, json!({"pool": true})),
            )
            .ok()
            .and_then(|reply| serde_json::from_value(reply).ok())
            .unwrap_or_default()
    }
}

impl SocketQuota {
    fn report_and_wait(
        &self,
        tool: Tool,
        report: Report,
        deadline: Instant,
        stop: &AtomicBool,
        wait: bool,
    ) -> Option<Progress> {
        let mut client = self.connect(deadline)?;
        let args = self.args(tool, serde_json::to_value(report).ok()?);
        client.set_timeout(remaining(deadline)?);
        let mut reply = client.call(DELEGATE_QUOTA, args).ok()?;
        let mut progress: Progress = serde_json::from_value(reply["progress"].take()).ok()?;
        if !wait || progress != Progress::Pending {
            return Some(progress);
        }
        let id = reply.get("id").and_then(Value::as_u64)?;
        while progress == Progress::Pending && !stop.load(Ordering::SeqCst) {
            let Some(left) = remaining(deadline) else {
                break;
            };
            std::thread::park_timeout(POLL.min(left));
            let Some(left) = remaining(deadline) else {
                break;
            };
            if stop.load(Ordering::SeqCst) {
                break;
            }
            client.set_timeout(left);
            let status = client.call(DELEGATE_QUOTA_STATUS, self.args(tool, json!({"id": id})));
            match status {
                Ok(reply) => progress = serde_json::from_value(reply).ok()?,
                Err(_) if remaining(deadline).is_none() => break,
                Err(_) => return None,
            }
        }
        Some(progress)
    }
}

fn remaining(deadline: Instant) -> Option<Duration> {
    let left = deadline.saturating_duration_since(Instant::now()).min(CALL);
    (!left.is_zero()).then_some(left)
}
