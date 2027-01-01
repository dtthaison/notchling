use crate::contract::Failure;
use notchling_engine::sessions::{Agent, AgentGroup};
use notchling_local_api::fit::LEFT_OUT;
use notchling_local_api::{Client, ClientError, ClientKind, DaemonStatus};
use serde_json::Value;
use std::path::Path;

#[path = "app_footprint.rs"]
pub(crate) mod app_footprint;

pub const NOT_RUNNING: i32 = crate::contract::NOT_RUNNING;

pub fn status_line(s: &DaemonStatus) -> String {
    let acting = match s.acting {
        Some(true) => "; acting on",
        Some(false) => "; acting off",
        None => "",
    };
    let files = s
        .files
        .map(|f| format!("; files {} of {}", f.open, f.limit))
        .unwrap_or_default();
    let connections = s
        .connections
        .map(|c| match c.unserved {
            0 => format!("; connections {} of {}", c.open, c.limit),
            n => format!("; connections {} of {}, {n} not served", c.open, c.limit),
        })
        .unwrap_or_default();
    format!(
        "notchlingd {}, pid {}, up {}s; clients: app {}, cli {}, hook {}{acting}{files}{connections}",
        s.version, s.pid, s.uptime_secs, s.clients.app, s.clients.cli, s.clients.hook
    )
}

fn group_name(g: AgentGroup) -> &'static str {
    match g {
        AgentGroup::NeedsInput => "needs input",
        AgentGroup::Working => "working",
        AgentGroup::Completed => "completed",
    }
}

pub fn session_lines(agents: &[Agent]) -> Vec<String> {
    if agents.is_empty() {
        return vec!["No sessions.".into()];
    }
    agents
        .iter()
        .map(|a| {
            format!(
                "{:<11}  {:<12}  {}  ({})",
                group_name(a.group),
                a.label,
                a.name,
                a.project
            )
        })
        .collect()
}

fn connect(socket: &Path) -> Result<Client, ClientError> {
    Client::connect(socket, ClientKind::Cli, env!("CARGO_PKG_VERSION"))
}

fn fail(e: ClientError, op: &str, json: bool) -> i32 {
    let mut failure = Failure::from_client(Some(op), e);
    if failure.reason == "not_running" {
        failure = failure.with_human(
            "notchling: the daemon isn't running. Start it with `notchling daemon`, or install the service with `notchling service install`.",
        );
    }
    failure.report(json)
}

fn status_json(s: &DaemonStatus, app_dir: &Path) -> serde_json::Result<String> {
    let value = app_footprint::with_app(serde_json::to_value(s)?, app_dir);
    serde_json::to_string_pretty(&value)
}

pub fn status(socket: &Path, app_dir: &Path, json: bool) -> i32 {
    match connect(socket).and_then(|mut c| c.status()) {
        Ok(s) if json => match status_json(&s, app_dir) {
            Ok(text) => {
                println!("{text}");
                0
            }
            Err(e) => Failure::failed(format!("notchling: {e}")).report(json),
        },
        Ok(s) => {
            println!("{}", status_line(&s));
            0
        }
        Err(e) => fail(e, notchling_local_api::ops::DAEMON_STATUS, json),
    }
}

pub fn list_every_tool(client: &mut Client) -> Result<Value, ClientError> {
    every_tool(client).map(|(list, _)| list)
}

fn every_tool(client: &mut Client) -> Result<(Value, u64), ClientError> {
    let (list, extras) = client.call_with_extras(
        notchling_local_api::ops::SESSIONS_LIST,
        serde_json::json!({"tools": "all"}),
    )?;
    let left_out = extras.get(LEFT_OUT).and_then(Value::as_u64);
    Ok((list, left_out.unwrap_or(0)))
}

fn left_out_line(left_out: u64) -> Option<String> {
    (left_out > 0).then(|| notchling_locale::chat::sessions_left_out(left_out))
}

pub fn sessions(socket: &Path, json: bool) -> i32 {
    let op = notchling_local_api::ops::SESSIONS_LIST;
    let mut client = match connect(socket) {
        Ok(c) => c,
        Err(e) => return fail(e, op, json),
    };
    let (list, left_out) = match every_tool(&mut client) {
        Ok(list) => list,
        Err(e) => return fail(e, op, json),
    };
    if json {
        println!(
            "{}",
            serde_json::to_string_pretty(&list).unwrap_or_else(|_| list.to_string())
        );
        return 0;
    }
    match serde_json::from_value::<Vec<Agent>>(list) {
        Ok(agents) => {
            for line in session_lines(&agents)
                .into_iter()
                .chain(left_out_line(left_out))
            {
                println!("{line}");
            }
            0
        }
        Err(e) => fail(ClientError::Protocol(e.to_string()), op, json),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use notchling_engine::sessions::AgentTarget;
    use notchling_local_api::wire::ClientCounts;

    #[cfg(unix)]
    #[test]
    fn sessions_asks_for_every_tool() {
        use notchling_local_api::{
            ops, Allowlist, ApiError, Caller, ConnectOptions, Handler, Limits, OpSpec, Server,
            ServerConfig,
        };
        use serde_json::json;
        use std::sync::{Arc, Mutex};

        struct Recorder(Arc<Mutex<Vec<Value>>>);

        impl Handler for Recorder {
            fn spec(&self, op: &str) -> Option<OpSpec> {
                (op == ops::SESSIONS_LIST).then_some(OpSpec::AGENT_READ)
            }

            fn call(&self, _: &Caller, _: &str, args: &Value) -> Result<Value, ApiError> {
                self.0
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .push(args.clone());
                Ok(json!([]))
            }
        }

        let folder =
            notchling_platform::files::short_temp().join(format!("nl-cs-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let socket = folder.join("s.sock");
        let asked = Arc::new(Mutex::new(Vec::new()));
        let server = Server::bind(
            ServerConfig {
                socket: socket.clone(),
                allowlist: Allowlist::new([std::env::current_exe().unwrap()]),
                events: None,
                version: "9.9.9".into(),
                limits: Limits::default(),
            },
            Arc::new(Recorder(asked.clone())),
        )
        .unwrap();
        let (handle, thread) = server.spawn().unwrap();
        let options = ConnectOptions {
            check_server: false,
            ..ConnectOptions::default()
        };
        let mut client = Client::connect_with(&socket, ClientKind::Cli, "0.1.0", &options).unwrap();
        let listed = list_every_tool(&mut client).unwrap();
        handle.shutdown();
        let _ = thread.join();
        let _ = std::fs::remove_dir_all(&folder);
        assert_eq!(listed, json!([]));
        assert_eq!(*asked.lock().unwrap(), vec![json!({"tools": "all"})]);
    }

    #[test]
    fn the_last_line_names_the_sessions_left_out() {
        assert_eq!(left_out_line(0), None);
        let one = left_out_line(1).unwrap();
        assert!(
            one.starts_with("The oldest finished session is not"),
            "{one}"
        );
        let many = left_out_line(3_200).unwrap();
        assert!(many.starts_with("The 3,200 oldest finished"), "{many}");
    }

    #[test]
    fn the_status_line() {
        let mut s = DaemonStatus {
            version: "0.1.0".into(),
            pid: 42,
            uptime_secs: 7,
            clients: ClientCounts {
                app: 1,
                cli: 2,
                hook: 0,
            },
            acting: None,
            files: None,
            connections: None,
        };
        assert_eq!(
            status_line(&s),
            "notchlingd 0.1.0, pid 42, up 7s; clients: app 1, cli 2, hook 0"
        );
        s.acting = Some(false);
        assert_eq!(
            status_line(&s),
            "notchlingd 0.1.0, pid 42, up 7s; clients: app 1, cli 2, hook 0; acting off"
        );
        s.acting = Some(true);
        assert!(status_line(&s).ends_with("; acting on"));
        s.files = Some(notchling_local_api::OpenFiles {
            open: 40,
            limit: 4096,
        });
        assert!(status_line(&s).ends_with("; acting on; files 40 of 4096"));
        let mut seats = notchling_local_api::OpenConnections {
            open: 9,
            limit: 64,
            unserved: 0,
        };
        s.connections = Some(seats);
        assert!(status_line(&s).ends_with("; files 40 of 4096; connections 9 of 64"));
        seats.unserved = 3;
        s.connections = Some(seats);
        assert!(status_line(&s).ends_with("; connections 9 of 64, 3 not served"));
    }

    #[test]
    fn session_lines_name_group_label_name_and_project() {
        let a = Agent {
            id: "x".into(),
            name: "fix the bug".into(),
            project: "notchling".into(),
            cwd: "/w".into(),
            group: AgentGroup::NeedsInput,
            label: "Question".into(),
            detail: None,
            since_ms: 0,
            target: AgentTarget::Job("ab".into()),
            suggested_reply: None,
            transcript_path: None,
            host: "Background".into(),
            headless: false,
            config_dir: None,
            command: None,
            resume_session_id: None,
            at_prompt: false,
            node: None,
            worktree_path: None,
            blocker: None,
        };
        let lines = session_lines(&[a]);
        assert_eq!(lines.len(), 1);
        assert!(lines[0].starts_with("needs input"));
        assert!(lines[0].contains("Question") && lines[0].ends_with("fix the bug  (notchling)"));
        assert_eq!(session_lines(&[]), vec!["No sessions.".to_string()]);
    }
}
