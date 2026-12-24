use super::config::{Server, Wire};
use super::stdio::{Launch, STARTED_MARK};
use super::vault::{self, RelayAsk, Vault};
use super::vault_refs::{self, Part};
use crate::relay;
use notchling_engine::providers::http_stream::HttpStream;
use notchling_engine::vault::VaultEntry;
use std::collections::BTreeMap;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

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

pub fn uses_vault(env: &BTreeMap<String, String>) -> bool {
    env.values().any(|value| {
        vault_refs::parse(value)
            .is_ok_and(|parts| parts.iter().any(|p| matches!(p, Part::Secret { .. })))
    })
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
        .map_err(|e| format!("MCP server {} couldn't start: {e}", server.shown_name()))?;
    collisions(server, &plain, &secret, &found)?;
    let mut script = format!("printf '%s\\n' {STARTED_MARK} >&2; ");
    let mut allowed: Vec<String> = plain.keys().cloned().collect();
    allowed.extend(SHELL_NAMES.iter().map(|n| n.to_string()));
    for (key, parts) in &secret {
        let value = vault_refs::shell_value(parts, &found)
            .map_err(|e| format!("MCP server {} couldn't start: {e}", server.shown_name()))?;
        script.push_str(&format!("{key}={value}; export {key}; "));
        allowed.push(key.clone());
    }
    script.push_str(&sweep(&allowed));
    script.push_str("exec \"$@\"");
    let mut all = vec!["secret".to_string(), "--live".to_string()];
    all.push(entries.join(","));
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
                    server.shown_name()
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
                    server.shown_name()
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

#[derive(Clone)]
pub struct Headers {
    pub list: Vec<(String, String)>,
    pub via: Option<Arc<dyn HttpStream>>,
}

pub fn http_headers(
    server: &Server,
    vault: Option<&dyn Vault>,
    folder: &Path,
    cancel: &AtomicBool,
) -> Result<Headers, String> {
    let Wire::Http { headers, url, .. } = &server.wire else {
        return Ok(Headers {
            list: Vec::new(),
            via: None,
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
            via: None,
        });
    }
    let failed = |e: String| {
        format!(
            "The headers of MCP server {} couldn't be read from the Vault: {e}",
            server.shown_name()
        )
    };
    if cancel.load(Ordering::SeqCst) {
        return Err(failed("The Vault request was cancelled.".into()));
    }
    let found = vault::lookup(vault, &entries).map_err(failed)?;
    let vault = vault
        .ok_or(vault::UNREACHABLE.to_string())
        .map_err(failed)?;
    let (mut list, mut vars) = (Vec::new(), Vec::new());
    for (name, parts) in &parsed {
        let mut text = String::new();
        for part in parts {
            match part {
                Part::Text(t) => text.push_str(t),
                Part::Secret { entry, field } => {
                    let var = vault::variable(&found, entry, *field)?;
                    text.push_str(&relay::placeholder(&var));
                    if !vars.contains(&var) {
                        vars.push(var);
                    }
                }
            }
        }
        list.push((name.clone(), text));
    }
    let via = relay::origin(url)
        .and_then(|origin| {
            let ask = RelayAsk {
                entries,
                vars,
                origin,
                folder: folder.to_path_buf(),
                allow_plain: plain_url(url),
            };
            vault.relay(&ask).ok_or(vault::NOT_GIVEN.to_string())
        })
        .map_err(failed)?;
    Ok(Headers {
        list,
        via: Some(via),
    })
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
