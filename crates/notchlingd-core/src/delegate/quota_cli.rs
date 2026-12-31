use crate::delegate_agent_view::from_session;
use notchling_engine::delegate::options::Tool;
use notchling_engine::delegate::pool::{Pool, PoolAccount};
use notchling_engine::delegate::quota_switch::{AccountQuota, Progress, QuotaSwitch, Report};
use notchling_local_api::wire::ops::{DELEGATE_QUOTA, DELEGATE_QUOTA_STATUS};
use notchling_local_api::{Client, ClientKind};
use serde_json::{json, Value};
use std::path::PathBuf;
use std::time::{Duration, Instant};

const CALL: Duration = Duration::from_secs(1);

pub(crate) struct SocketQuota {
    pub socket: PathBuf,
    pub home: PathBuf,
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
        from_session(args)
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

    fn report(&self, tool: Tool, report: Report, deadline: Instant) -> Progress {
        self.send_report(tool, report, deadline)
            .unwrap_or(Progress::Ignored)
    }

    fn agy_home(
        &self,
        account: &str,
        options: &notchling_engine::delegate::options::Options,
        deps: &mut notchling_engine::delegate::deps::Deps,
    ) -> Result<notchling_engine::delegate::quota_switch::AgyFinish, String> {
        crate::delegate_agy_cli::private_home(&self.socket, &self.home, account, options, deps)
    }

    fn agy_reading(&self, id: &str, claim: &str, left: Duration) {
        let _ =
            crate::delegate_agy_cli::socket_call(&self.socket, left.min(Duration::from_secs(12)))(
                notchling_local_api::wire::ops::DELEGATE_AGY_DONE,
                json!({"id":id,"claim":claim,"reading":true}),
            );
    }

    fn codex_home(&self, account: &str, finish: bool, nonce: &str, deadline: Instant) -> bool {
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
                "account": account, "codexHome": if finish { "finish" } else { "prepare" },
                "nonce": nonce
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

    fn unmoved(&self, tool: Tool, account: &str, model: &str, deadline: Instant) {
        let Some(mut client) = self.connect(deadline) else {
            return;
        };
        let Some(timeout) = remaining(deadline) else {
            return;
        };
        client.set_timeout(timeout);
        let args = self.args(
            tool,
            json!({"account": account, "model": model, "unmoved": true}),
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
        let query = pool_query(&|name| std::env::var(name).ok());
        client
            .call(DELEGATE_QUOTA_STATUS, self.args(tool, query))
            .ok()
            .and_then(|reply| serde_json::from_value(reply).ok())
            .unwrap_or_default()
    }
}

impl SocketQuota {
    fn send_report(&self, tool: Tool, report: Report, deadline: Instant) -> Option<Progress> {
        let mut client = self.connect(deadline)?;
        let args = self.args(tool, serde_json::to_value(report).ok()?);
        client.set_timeout(remaining(deadline)?);
        let mut reply = client.call(DELEGATE_QUOTA, args).ok()?;
        serde_json::from_value(reply["progress"].take()).ok()
    }
}

fn remaining(deadline: Instant) -> Option<Duration> {
    let left = deadline.saturating_duration_since(Instant::now()).min(CALL);
    (!left.is_zero()).then_some(left)
}

fn pool_query(get: &dyn Fn(&str) -> Option<String>) -> Value {
    let mut query = json!({"pool": true});
    if let Some(dir) = get(crate::delegate_claude_cli::CONFIG_DIR) {
        query["config_dir"] = json!(dir);
    }
    query
}

#[cfg(test)]
#[path = "quota_cli_tests.rs"]
mod tests;
