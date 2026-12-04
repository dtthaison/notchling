use super::config::{Server, Wire};
use super::stdio::Launch;
use super::vault_refs::{self, Part};
use std::collections::BTreeMap;
use std::io::Read;
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

const BASE_NAMES: [&str; 8] = [
    "PATH", "HOME", "USER", "LANG", "LC_ALL", "TMPDIR", "SHELL", "TERM",
];
const WINDOWS_NAMES: [&str; 6] = [
    "SystemRoot",
    "PATHEXT",
    "USERPROFILE",
    "APPDATA",
    "TEMP",
    "TMP",
];
const NO_VAULT: &str = "Vault secrets in an MCP server need macOS or Linux for now.";

pub fn base_env(get: &dyn Fn(&str) -> Option<String>) -> BTreeMap<String, String> {
    let extra: &[&str] = if cfg!(windows) { &WINDOWS_NAMES } else { &[] };
    BASE_NAMES
        .iter()
        .chain(extra)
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
    if !cfg!(unix) {
        return Err(NO_VAULT.into());
    }
    let mut entries: Vec<String> = Vec::new();
    let mut script = String::new();
    let mut names: Vec<String> = Vec::new();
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
        for part in parts {
            if let Part::Secret { entry, field } = part {
                let name = vault_refs::variable(entry, *field);
                if !names.contains(&name)
                    && !plain.contains_key(&name)
                    && !secret.iter().any(|(k, _)| *k == name)
                {
                    names.push(name);
                }
            }
        }
    }
    if !names.is_empty() {
        script.push_str(&format!("unset {}; ", names.join(" ")));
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

fn resolve(
    parts: &[Part],
    program: &Path,
    base: &BTreeMap<String, String>,
    limit: Duration,
) -> Result<String, String> {
    if !cfg!(unix) {
        return Err(NO_VAULT.into());
    }
    let mut entries: Vec<String> = Vec::new();
    for part in parts {
        if let Part::Secret { entry, .. } = part {
            if !entries.contains(entry) {
                entries.push(entry.clone());
            }
        }
    }
    let mut args = vec!["secret".to_string()];
    args.extend(entries);
    args.extend([
        "--".into(),
        "/bin/sh".into(),
        "-c".into(),
        format!("printf %s {}", vault_refs::shell_value(parts)),
    ]);
    let mut child = Command::new(program)
        .args(&args)
        .env_clear()
        .envs(base)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| format!("couldn't run {}: {e}", program.display()))?;
    let mut stdout = child.stdout.take().ok_or("couldn't read the answer")?;
    let reader = std::thread::spawn(move || {
        let mut bytes = Vec::new();
        let _ = (&mut stdout).take(64 * 1024).read_to_end(&mut bytes);
        bytes
    });
    let end = Instant::now() + limit;
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) if Instant::now() < end => std::thread::sleep(Duration::from_millis(20)),
            Ok(None) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err("it took too long".into());
            }
            Err(e) => return Err(e.to_string()),
        }
    };
    let bytes = reader.join().unwrap_or_default();
    if !status.success() {
        return Err(format!("notchling secret stopped with {status}"));
    }
    let text = String::from_utf8(bytes).map_err(|_| "the value isn't text".to_string())?;
    if text.contains(['\r', '\n', '\0']) {
        return Err("the value has a line break".into());
    }
    Ok(text)
}

pub fn http_headers(
    server: &Server,
    program: &Path,
    base: &BTreeMap<String, String>,
) -> Result<Vec<(String, String)>, String> {
    let Wire::Http { headers, .. } = &server.wire else {
        return Ok(Vec::new());
    };
    let limit = Duration::from_secs(server.start_secs);
    let mut out = Vec::new();
    for (name, value) in headers {
        if !vault_refs::has_refs(value) {
            out.push((name.clone(), value.clone()));
            continue;
        }
        let parts = vault_refs::parse(value)?;
        let text = resolve(&parts, program, base, limit).map_err(|e| {
            format!(
                "The header {name} of MCP server {} couldn't be read from the Vault: {e}.",
                server.name
            )
        })?;
        out.push((name.clone(), text));
    }
    Ok(out)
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
