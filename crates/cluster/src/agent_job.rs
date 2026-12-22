use serde_json::Value;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AgentJob<'a> {
    pub folder: &'a str,
    pub text: &'a str,
    pub endpoint: &'a str,
    pub model: Option<&'a str>,
}

fn field<'a>(args: &'a Value, key: &str) -> Option<&'a str> {
    args.get(key)
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|v| !v.is_empty() && !v.contains('\0'))
}

impl<'a> AgentJob<'a> {
    pub fn of(args: &'a Value) -> Result<AgentJob<'a>, String> {
        let folder = field(args, "folder")
            .filter(|f| std::path::Path::new(f).is_absolute())
            .ok_or("folder is an absolute path")?;
        let text = field(args, "text").ok_or("text is needed")?;
        let endpoint = field(args, "endpoint").ok_or("endpoint is needed")?;
        Ok(AgentJob {
            folder,
            text,
            endpoint,
            model: field(args, "model"),
        })
    }
}

pub fn endpoint_missing(name: &str) -> String {
    format!("There is no endpoint named {name} on this machine. Add it in Accounts on that machine first.")
}

pub fn agent_argv(exe: &str, job: &AgentJob) -> Vec<String> {
    let mut argv: Vec<String> = [
        exe,
        "agent",
        job.folder,
        "-p",
        job.text,
        "--endpoint",
        job.endpoint,
    ]
    .iter()
    .map(|s| s.to_string())
    .collect();
    if let Some(model) = job.model {
        argv.push("--model".to_string());
        argv.push(model.to_string());
    }
    argv
}

pub fn quote(arg: &str) -> String {
    format!("'{}'", arg.replace('\'', "'\\''"))
}

pub fn agent_command(exe: &str, job: &AgentJob) -> String {
    agent_argv(exe, job)
        .iter()
        .map(|a| quote(a.as_str()))
        .collect::<Vec<_>>()
        .join(" ")
}
