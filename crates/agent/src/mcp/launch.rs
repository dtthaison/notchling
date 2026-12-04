use super::config::{Server, Wire};
use super::stdio::Launch;
use super::vault_refs::{self, Part};
use std::collections::BTreeMap;
use std::path::Path;

pub fn base_env(get: &dyn Fn(&str) -> Option<String>) -> BTreeMap<String, String> {
    [
        "PATH", "HOME", "USER", "LANG", "LC_ALL", "TMPDIR", "SHELL", "TERM",
    ]
    .iter()
    .filter_map(|k| get(k).map(|v| (k.to_string(), v)))
    .collect()
}

pub fn stdio_launch(
    server: &Server,
    base: &BTreeMap<String, String>,
    secret_program: &Path,
) -> Result<Launch, String> {
    let Wire::Stdio { command, args, env } = &server.wire else {
        return Err("not a command server".into());
    };
    let mut plain = base.clone();
    let mut secret: Vec<(String, Vec<Part>)> = Vec::new();
    for (key, value) in env {
        let parts = vault_refs::parse(value)?;
        if parts.iter().any(|p| matches!(p, Part::Secret { .. })) {
            secret.push((key.clone(), parts));
        } else {
            plain.insert(key.clone(), value.clone());
        }
    }
    if secret.is_empty() {
        return Ok(Launch {
            program: command.clone(),
            args: args.clone(),
            env: plain,
        });
    }
    let mut entries: Vec<String> = Vec::new();
    let mut script = String::new();
    for (key, parts) in &secret {
        for part in parts {
            if let Part::Secret { entry, .. } = part {
                if !entries.contains(entry) {
                    entries.push(entry.clone());
                }
            }
        }
        script.push_str(&format!(
            "{key}={}; export {key}; ",
            vault_refs::shell_value(parts)
        ));
    }
    script.push_str("exec \"$@\"");
    let mut all = vec!["secret".to_string()];
    all.extend(entries);
    all.extend([
        "--".into(),
        "/bin/sh".into(),
        "-c".into(),
        script,
        "mcp".into(),
    ]);
    all.push(command.clone());
    all.extend(args.iter().cloned());
    Ok(Launch {
        program: secret_program.display().to_string(),
        args: all,
        env: plain,
    })
}

pub fn http_headers(server: &Server) -> Result<Vec<(String, String)>, String> {
    let Wire::Http { headers, .. } = &server.wire else {
        return Ok(Vec::new());
    };
    for (name, value) in headers {
        if vault_refs::has_refs(value) {
            return Err(format!(
                "The header {name} of MCP server {} uses a Vault secret. HTTP headers can't be resolved from the Vault yet; run the server through a command (stdio) instead.",
                server.name
            ));
        }
    }
    Ok(headers
        .iter()
        .map(|(k, v)| (k.clone(), v.clone()))
        .collect())
}

pub fn loopback(url: &str) -> bool {
    notchling_engine::providers::http_stream::Url::parse(url)
        .map(|u| {
            let host = u.host.trim_matches(['[', ']']).to_ascii_lowercase();
            host == "localhost" || host == "::1" || host.starts_with("127.")
        })
        .unwrap_or(false)
}

pub fn plain_url(url: &str) -> bool {
    url.len() >= 7 && url[..7].eq_ignore_ascii_case("http://")
}
