use super::config::{Server, Wire};
use super::stdio::Launch;
use super::vault::{self, Vault};
use super::vault_refs::{self, Field, Part};
use notchling_engine::vault::VaultEntry;
use std::collections::BTreeMap;
use std::path::Path;
use std::time::Duration;
use zeroize::Zeroize;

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
    vault: Option<&dyn Vault>,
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
    let entries = referenced(secret.iter().map(|(_, parts)| parts.as_slice()));
    let found = vault::lookup(vault, &entries)
        .map_err(|e| format!("MCP server {} couldn't start: {e}", server.name))?;
    collisions(server, &plain, &secret, &found)?;
    let mut script = String::new();
    let mut allowed: Vec<String> = plain.keys().cloned().collect();
    allowed.extend(SHELL_NAMES.iter().map(|n| n.to_string()));
    for (key, parts) in &secret {
        let value = vault_refs::shell_value(parts, &found)
            .map_err(|e| format!("MCP server {} couldn't start: {e}", server.name))?;
        script.push_str(&format!("{key}={value}; export {key}; "));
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

fn referenced<'a>(lists: impl Iterator<Item = &'a [Part]>) -> Vec<String> {
    let mut entries: Vec<String> = Vec::new();
    for parts in lists {
        for part in parts {
            if let Part::Secret { entry, .. } = part {
                if !entries.contains(entry) {
                    entries.push(entry.clone());
                }
            }
        }
    }
    entries
}

fn collisions(
    server: &Server,
    plain: &BTreeMap<String, String>,
    secret: &[(String, Vec<Part>)],
    found: &BTreeMap<String, VaultEntry>,
) -> Result<(), String> {
    for (name, entry) in found {
        for var in entry.all_variables().into_iter().filter(|v| !v.is_empty()) {
            if plain.contains_key(&var) {
                return Err(format!(
                    "MCP server {} sets {var}, and the Vault entry {name} sets it too. Rename one of them.",
                    server.name
                ));
            }
            let clash = secret.iter().any(|(key, parts)| {
                *key == var
                    && !matches!(parts.as_slice(), [Part::Secret { entry, field }]
                        if vault::variable(found, entry, *field).as_deref() == Ok(var.as_str()))
            });
            if clash {
                return Err(format!(
                    "MCP server {} sets {var}, and the Vault entry {name} sets it too. Rename one of them.",
                    server.name
                ));
            }
        }
    }
    Ok(())
}

fn sweep(allowed: &[String]) -> String {
    format!(
        "eval \"$(LC_ALL=C; export LC_ALL; /usr/bin/env | while IFS= read -r l; do case \"$l\" in ([A-Za-z_]*=*) v=${{l%%=*}}; case \"$v\" in (*[!A-Za-z0-9_]*) ;; (*) case \" {} \" in (*\" $v \"*) ;; (*) printf 'command unset %s 2>/dev/null || :; ' \"$v\";; esac;; esac;; (*) ;; esac; done)\"; ",
        allowed.join(" ")
    )
}

pub struct Headers {
    pub list: Vec<(String, String)>,
    pub secrets: Vec<String>,
}

pub const MIN_MASKED: usize = 8;

pub fn http_headers(
    server: &Server,
    vault: Option<&dyn Vault>,
    folder: &Path,
) -> Result<Headers, String> {
    let Wire::Http { headers, .. } = &server.wire else {
        return Ok(Headers {
            list: Vec::new(),
            secrets: Vec::new(),
        });
    };
    let mut parsed: Vec<(String, Vec<Part>)> = Vec::new();
    for (name, value) in headers {
        parsed.push((name.clone(), vault_refs::parse(value)?));
    }
    let entries = referenced(parsed.iter().map(|(_, parts)| parts.as_slice()));
    if entries.is_empty() {
        return Ok(Headers {
            list: headers
                .iter()
                .map(|(k, v)| (k.clone(), v.clone()))
                .collect(),
            secrets: Vec::new(),
        });
    }
    let failed = |e: String| {
        format!(
            "The headers of MCP server {} couldn't be read from the Vault: {e}",
            server.name
        )
    };
    let found = vault::lookup(vault, &entries).map_err(failed)?;
    let names: Vec<&String> = parsed
        .iter()
        .filter(|(_, parts)| parts.iter().any(|p| matches!(p, Part::Secret { .. })))
        .map(|(name, _)| name)
        .collect();
    let reason = format!(
        "notchling agent: headers {} of MCP server {}",
        names
            .iter()
            .map(|n| n.as_str())
            .collect::<Vec<_>>()
            .join(", "),
        server.name
    );
    let mut env = vault
        .ok_or(vault::UNREACHABLE.to_string())
        .and_then(|v| {
            v.values(
                &entries,
                &reason,
                folder,
                Duration::from_secs(server.start_secs),
            )
        })
        .map_err(failed)?;
    let built = build_headers(server, &parsed, &found, &env);
    for value in env.values_mut() {
        value.zeroize();
    }
    built
}

fn build_headers(
    server: &Server,
    parsed: &[(String, Vec<Part>)],
    found: &BTreeMap<String, VaultEntry>,
    env: &BTreeMap<String, String>,
) -> Result<Headers, String> {
    let mut list = Vec::new();
    let mut secrets: Vec<String> = Vec::new();
    for (name, parts) in parsed {
        let mut text = String::new();
        for part in parts {
            match part {
                Part::Text(t) => text.push_str(t),
                Part::Secret { entry, field } => {
                    let var = vault::variable(found, entry, *field)?;
                    let value = env.get(&var).filter(|v| !v.is_empty()).ok_or_else(|| {
                        format!(
                            "The header {name} of MCP server {} needs {entry} from the Vault, and it's empty.",
                            server.name
                        )
                    })?;
                    if value.contains(['\r', '\n']) {
                        return Err(format!(
                            "The header {name} of MCP server {} can't hold {entry}: the value has a line break.",
                            server.name
                        ));
                    }
                    if *field != Field::Username
                        && value.len() >= MIN_MASKED
                        && !secrets.contains(value)
                    {
                        secrets.push(value.clone());
                    }
                    text.push_str(value);
                }
            }
        }
        list.push((name.clone(), text));
    }
    Ok(Headers { list, secrets })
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
