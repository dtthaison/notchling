use super::spec::{Kind, Pair, Scope, Spec};
use std::collections::BTreeMap;

pub const LIST_ARGV: [&str; 2] = ["mcp", "list"];

fn value_of(pair: &Pair, secrets: &BTreeMap<String, String>) -> Result<String, String> {
    match (&pair.value, &pair.vault) {
        (Some(v), None) => Ok(v.clone()),
        (None, Some(entry)) => secrets
            .get(entry)
            .cloned()
            .ok_or_else(|| format!("{entry} has no value from the Vault.")),
        _ => Err(format!("{} needs a value or a Vault entry.", pair.key)),
    }
}

pub fn add_argv(spec: &Spec, secrets: &BTreeMap<String, String>) -> Result<Vec<String>, String> {
    spec.check()?;
    let mut argv: Vec<String> = ["mcp", "add", "--scope", spec.scope.word(), "--transport"]
        .into_iter()
        .map(str::to_string)
        .collect();
    argv.push(spec.kind.word().to_string());
    argv.push(spec.name.clone());
    match spec.kind {
        Kind::Stdio => {
            if !spec.env.is_empty() {
                argv.push("--env".to_string());
                for pair in &spec.env {
                    argv.push(format!("{}={}", pair.key, value_of(pair, secrets)?));
                }
            }
            argv.push("--".to_string());
            argv.push(spec.command.clone().unwrap_or_default().trim().to_string());
            argv.extend(spec.args.iter().cloned());
        }
        Kind::Http | Kind::Sse => {
            argv.push(spec.url.clone().unwrap_or_default().trim().to_string());
            if !spec.headers.is_empty() {
                argv.push("--header".to_string());
                for pair in &spec.headers {
                    argv.push(format!("{}: {}", pair.key, value_of(pair, secrets)?));
                }
            }
        }
    }
    Ok(argv)
}

pub fn remove_argv(name: &str, scope: Option<Scope>) -> Vec<String> {
    let mut argv: Vec<String> = vec!["mcp".into(), "remove".into()];
    if let Some(scope) = scope {
        argv.push("--scope".into());
        argv.push(scope.word().into());
    }
    argv.push(name.into());
    argv
}

pub fn show_argv(name: &str) -> Vec<String> {
    vec!["mcp".into(), "get".into(), name.into()]
}

pub fn login_argv(name: &str) -> Vec<String> {
    vec![
        "mcp".into(),
        "login".into(),
        "--no-browser".into(),
        name.into(),
    ]
}
