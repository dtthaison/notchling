use super::agent_target;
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

fn write_root(file: &Path, root: &Value) -> Result<(), String> {
    let body = serde_json::to_string_pretty(root).map_err(|e| e.to_string())?;
    if let Some(parent) = file.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let tmp = file.with_extension(format!("json.tmp{}", std::process::id()));
    std::fs::write(&tmp, body).map_err(|e| e.to_string())?;
    std::fs::rename(&tmp, file).map_err(|e| {
        let _ = std::fs::remove_file(&tmp);
        e.to_string()
    })
}

fn edit_roles(file: &Path, change: impl FnOnce(&mut Map<String, Value>)) -> Result<(), String> {
    let mut root = match std::fs::read_to_string(file) {
        Ok(text) => serde_json::from_str::<Value>(&text)
            .ok()
            .filter(Value::is_object)
            .ok_or_else(|| words::agent_pick_bad_file(&file.to_string_lossy()))?,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => json!({}),
        Err(e) => return Err(e.to_string()),
    };
    let section = root
        .as_object_mut()
        .map(|o| o.entry(SECTION).or_insert_with(|| json!({})));
    let Some(section) = section.and_then(Value::as_object_mut) else {
        return Err(words::agent_pick_bad_file(&file.to_string_lossy()));
    };
    let roles = section.entry("roles").or_insert_with(|| json!({}));
    if !roles.is_object() {
        *roles = json!({});
    }
    if let Some(roles) = roles.as_object_mut() {
        change(roles);
    }
    write_root(file, &root)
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
    edit_roles(override_file, |roles| {
        roles.insert(role, entry);
    })
}

pub fn unpick(override_file: &Path, role: &str) -> Result<(), String> {
    let role = role.trim().to_lowercase();
    if Role::parse(&role).is_none() {
        return Err(words::agent_pick_bad_role(&role));
    }
    edit_roles(override_file, |roles| {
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
