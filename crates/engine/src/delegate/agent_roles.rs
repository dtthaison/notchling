use super::agent_target;
#[path = "agent_roles_text.rs"]
mod agent_roles_text;
use crate::cost_profile::Role;
use notchling_locale::delegate as words;
use serde_json::{json, Map, Value};
use std::collections::BTreeMap;
use std::io::Write;
use std::path::Path;

pub const SECTION: &str = "agent";
pub const USAGE: &str = "Usage: notchling delegate-models --pick <role> --endpoint <name> --model <model> [--effort <level>] [--json]\n       notchling delegate-models --unpick <role> [--json]";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AgentPick {
    pub endpoint: String,
    pub model: String,
    pub effort: String,
}

fn read_root(file: &Path) -> Option<Value> {
    let text = std::fs::read_to_string(file).ok()?;
    serde_json::from_str::<Value>(&text).ok()
}

pub fn load(override_file: Option<&Path>) -> BTreeMap<String, AgentPick> {
    let root = override_file.and_then(read_root);
    let roles = root
        .as_ref()
        .and_then(|r| r.get(SECTION))
        .and_then(|s| s.get("roles"))
        .and_then(Value::as_object);
    let mut out = BTreeMap::new();
    for (role, pick) in roles.into_iter().flatten() {
        let text = |k: &str| {
            pick.get(k)
                .and_then(Value::as_str)
                .map(|s| s.trim().to_string())
                .unwrap_or_default()
        };
        let (endpoint, model) = (text("endpoint"), text("model"));
        if Role::parse(&role.to_lowercase()).is_none() || endpoint.is_empty() || model.is_empty() {
            continue;
        }
        out.insert(
            role.to_lowercase(),
            AgentPick {
                endpoint,
                model,
                effort: text("effort"),
            },
        );
    }
    out
}

pub fn for_role(override_file: Option<&Path>, role: &str) -> Option<AgentPick> {
    load(override_file).remove(&role.trim().to_lowercase())
}

const MAX_LINK_HOPS: usize = 40;

fn resolve_links(path: &Path) -> Result<std::path::PathBuf, String> {
    let mut current = path.to_path_buf();
    for _ in 0..MAX_LINK_HOPS {
        match std::fs::symlink_metadata(&current) {
            Ok(meta) if meta.file_type().is_symlink() => {
                let link = std::fs::read_link(&current).map_err(|e| e.to_string())?;
                current = match current.parent() {
                    Some(parent) if link.is_relative() => parent.join(link),
                    _ => link,
                };
            }
            _ => return Ok(current),
        }
    }
    Err(words::agent_pick_bad_file(&path.to_string_lossy()))
}

fn edit_roles(
    file: &Path,
    create: bool,
    change: impl FnOnce(&mut Map<String, Value>),
) -> Result<(), String> {
    let target = resolve_links(file)?;
    let bad = || words::agent_pick_bad_file(&file.to_string_lossy());
    if !create && std::fs::symlink_metadata(&target).is_err() {
        return Ok(());
    }
    let _lock = agent_roles_text::lock(&target)?;
    let text = match std::fs::read_to_string(&target) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound && !create => return Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(e) => return Err(e.to_string()),
    };
    let root = if text.trim().is_empty() {
        json!({})
    } else {
        serde_json::from_str::<Value>(&text)
            .ok()
            .filter(Value::is_object)
            .ok_or_else(bad)?
    };
    let section = root.get(SECTION);
    if section.is_some_and(|s| !s.is_object()) {
        return Err(bad());
    }
    let current = section.and_then(|s| s.get("roles"));
    if current.is_some_and(|r| !r.is_object()) {
        return Err(bad());
    }
    if current.is_none() && !create {
        return Ok(());
    }
    let mut roles = current
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    let before = roles.clone();
    change(&mut roles);
    if roles == before && current.is_some() {
        return Ok(());
    }
    let roles_text = serde_json::to_string(&roles).map_err(|e| e.to_string())?;
    let body = agent_roles_text::with_roles(&text, SECTION, &roles_text).ok_or_else(bad)?;
    if let Some(parent) = target.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    notchling_platform::files::write_private_no_follow(&target, body.as_bytes())
        .map_err(|e| e.to_string())
}

pub fn pick(
    override_file: &Path,
    endpoints_file: Option<&Path>,
    role: &str,
    pick: &AgentPick,
) -> Result<(), String> {
    let role = role.trim().to_lowercase();
    if Role::parse(&role).is_none() {
        return Err(words::agent_pick_bad_role(&role));
    }
    if pick.model.trim().is_empty() {
        return Err(words::agent_needs_model().to_string());
    }
    if !agent_target::endpoint_known(endpoints_file, &pick.endpoint) {
        return Err(words::agent_no_endpoint(&pick.endpoint));
    }
    let mut entry = json!({
        "endpoint": pick.endpoint.trim().to_lowercase(),
        "model": pick.model.trim(),
    });
    if !pick.effort.trim().is_empty() {
        entry["effort"] = json!(pick.effort.trim());
    }
    edit_roles(override_file, true, |roles| {
        roles.insert(role, entry);
    })
}

pub fn unpick(override_file: &Path, role: &str) -> Result<(), String> {
    let role = role.trim().to_lowercase();
    if Role::parse(&role).is_none() {
        return Err(words::agent_pick_bad_role(&role));
    }
    edit_roles(override_file, false, |roles| {
        roles.remove(&role);
    })
}

pub fn wants(args: &[String]) -> bool {
    args.iter().any(|a| a == "--pick" || a == "--unpick")
}

pub fn run(
    args: &[String],
    json: bool,
    override_file: Option<&Path>,
    endpoints_file: Option<&Path>,
    out: &mut dyn Write,
) -> i32 {
    let mut role: Option<(bool, String)> = None;
    let mut endpoint = String::new();
    let mut model = String::new();
    let mut effort = String::new();
    let mut json = json;
    let mut it = args.iter();
    while let Some(a) = it.next() {
        let slot = match a.as_str() {
            "--json" => {
                json = true;
                continue;
            }
            "--pick" | "--unpick" => {
                let Some(v) = it.next() else {
                    let _ = writeln!(out, "{USAGE}");
                    return 2;
                };
                role = Some((a == "--pick", v.clone()));
                continue;
            }
            "--endpoint" => &mut endpoint,
            "--model" => &mut model,
            "--effort" => &mut effort,
            _ => {
                let _ = writeln!(out, "{USAGE}");
                return 2;
            }
        };
        let Some(v) = it.next() else {
            let _ = writeln!(out, "{USAGE}");
            return 2;
        };
        *slot = v.clone();
    }
    let (Some((picking, role)), Some(file)) = (role, override_file) else {
        let _ = writeln!(out, "{USAGE}");
        return 2;
    };
    if picking && endpoint.trim().is_empty() {
        let _ = writeln!(out, "{}\n{USAGE}", words::agent_needs_endpoint());
        return 2;
    }
    let done = if picking {
        let chosen = AgentPick {
            endpoint: endpoint.clone(),
            model: model.clone(),
            effort: effort.clone(),
        };
        pick(file, endpoints_file, &role, &chosen)
    } else {
        unpick(file, &role)
    };
    let role = role.trim().to_lowercase();
    if json {
        let mut v = json!({"role": role, "ok": done.is_ok()});
        if picking {
            v["tool"] = json!(agent_target::AgentCli::NAME);
            v["endpoint"] = json!(endpoint.trim().to_lowercase());
            v["model"] = json!(model.trim());
        }
        if let Err(e) = &done {
            v["error"] = json!(e);
        }
        let _ = writeln!(out, "{v}");
    } else {
        match &done {
            Ok(()) if picking => {
                let _ = writeln!(
                    out,
                    "{}",
                    words::agent_picked(&format!(
                        "{role}: {} --endpoint {} --model {}",
                        agent_target::AgentCli::NAME,
                        endpoint.trim().to_lowercase(),
                        model.trim()
                    ))
                );
            }
            Ok(()) => {
                let _ = writeln!(out, "{}", words::agent_unpicked(&role));
            }
            Err(e) => {
                let _ = writeln!(out, "{e}");
            }
        }
    }
    i32::from(done.is_err())
}

#[cfg(test)]
#[path = "agent_roles_tests.rs"]
mod tests;
