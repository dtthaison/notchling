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
const WINDOWS_NAMES: [&str; 11] = [
    "SystemRoot",
    "PATHEXT",
    "USERPROFILE",
    "APPDATA",
    "TEMP",
    "TMP",
    "COMSPEC",
    "LOCALAPPDATA",
    "ProgramFiles",
    "ProgramFiles(x86)",
    "ProgramData",
];
const SHELL_NAMES: [&str; 4] = ["PWD", "OLDPWD", "SHLVL", "_"];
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
    let mut allowed: Vec<String> = plain.keys().cloned().collect();
    allowed.extend(SHELL_NAMES.iter().map(|n| n.to_string()));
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
        allowed.push(key.clone());
    }
    script.push_str(&sweep(&allowed));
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

fn sweep(allowed: &[String]) -> String {
    format!(
        "eval \"$(/usr/bin/env | while IFS= read -r l; do case \"$l\" in ([A-Za-z_]*=*) v=${{l%%=*}}; case \"$v\" in (*[!A-Za-z0-9_]*) ;; (*) case \" {} \" in (*\" $v \"*) ;; (*) printf 'unset %s; ' \"$v\";; esac;; esac;; (*) ;; esac; done)\"; ",
        allowed.join(" ")
    )
}

fn resolve(
    parts: &[Part],
    program: &Path,
    base: &BTreeMap<String, String>,
    limit: Duration,
) -> Result<(String, Vec<String>), String> {
    if !cfg!(unix) {
        return Err(NO_VAULT.into());
    }
    let mut entries: Vec<String> = Vec::new();
    let mut variables: Vec<String> = Vec::new();
    for part in parts {
        if let Part::Secret { entry, field } = part {
            if !entries.contains(entry) {
                entries.push(entry.clone());
            }
            variables.push(format!("\"${{{}}}\"", vault_refs::variable(entry, *field)));
        }
    }
    let mut args = vec!["secret".to_string()];
    args.extend(entries);
    args.extend([
        "--".into(),
        "/bin/sh".into(),
        "-c".into(),
        format!("printf '%s\\0' {}", variables.join(" ")),
    ]);
    let mut command = Command::new(program);
    command
        .args(&args)
        .env_clear()
        .envs(base)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        command.process_group(0);
    }
    let mut child = command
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
                #[cfg(unix)]
                super::stdio::kill_group(child.id());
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
    let mut values: Vec<String> = text.split('\0').map(str::to_string).collect();
    values.pop();
    if values.len() != variables.len() || values.iter().any(|v| v.contains(['\r', '\n'])) {
        return Err("the value has a line break".into());
    }
    let mut next = values.iter();
    let mut joined = String::new();
    for part in parts {
        match part {
            Part::Text(text) => joined.push_str(text),
            Part::Secret { .. } => joined.push_str(next.next().map(String::as_str).unwrap_or("")),
        }
    }
    Ok((joined, values))
}

pub struct Headers {
    pub list: Vec<(String, String)>,
    pub secrets: Vec<String>,
}

pub fn http_headers(
    server: &Server,
    program: &Path,
    base: &BTreeMap<String, String>,
) -> Result<Headers, String> {
    let Wire::Http { headers, .. } = &server.wire else {
        return Ok(Headers {
            list: Vec::new(),
            secrets: Vec::new(),
        });
    };
    let limit = Duration::from_secs(server.start_secs);
    let mut out = Vec::new();
    let mut secrets = Vec::new();
    for (name, value) in headers {
        if !vault_refs::has_refs(value) {
            out.push((name.clone(), value.clone()));
            continue;
        }
        let parts = vault_refs::parse(value)?;
        let (text, values) = resolve(&parts, program, base, limit).map_err(|e| {
            format!(
                "The header {name} of MCP server {} couldn't be read from the Vault: {e}.",
                server.name
            )
        })?;
        secrets.extend(values.into_iter().filter(|v| !v.is_empty()));
        out.push((name.clone(), text));
    }
    Ok(Headers { list: out, secrets })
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
