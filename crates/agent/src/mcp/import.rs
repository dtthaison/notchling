use super::config::{self, Origin, Server, Wire};
use super::gate;
use super::mask;
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source {
    Claude,
    Codex,
    Antigravity,
}

impl Source {
    pub fn parse(text: &str) -> Option<Source> {
        match text {
            "claude" => Some(Source::Claude),
            "codex" => Some(Source::Codex),
            "antigravity" | "agy" => Some(Source::Antigravity),
            _ => None,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Source::Claude => "claude",
            Source::Codex => "codex",
            Source::Antigravity => "antigravity",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Need {
    pub key: String,
    pub entry: String,
    pub request: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Found {
    pub server: Server,
    pub from: String,
    pub needs: Vec<Need>,
}

#[derive(Debug, Default)]
pub struct Import {
    pub found: Vec<Found>,
    pub warnings: Vec<String>,
}

impl Found {
    pub fn to_json(&self) -> Value {
        json!({
            "name": self.server.shown_name(),
            "kind": self.server.kind(),
            "from": self.from,
            "summary": self.server.summary(),
            "secrets": self.needs.iter().map(|n| json!({
                "key": n.key, "entry": n.entry, "request": n.request,
            })).collect::<Vec<_>>(),
        })
    }
}

pub fn entry_name(server: &str, key: &str) -> String {
    let key: String = key
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() {
                c.to_ascii_lowercase()
            } else {
                '-'
            }
        })
        .collect();
    let mut name = format!("mcp-{server}-{}", key.trim_matches('-'));
    name.truncate(64);
    name.trim_end_matches(['-', '.', '_']).to_string()
}

fn quote(text: &str) -> String {
    format!("'{}'", text.replace('\'', "'\\''"))
}

fn request_line(entry: &str, server: &Server, key: &str) -> String {
    let url = match &server.wire {
        Wire::Http { url, .. } => format!(" --url {}", quote(&gate::shown_url(url))),
        Wire::Stdio { .. } => String::new(),
    };
    format!(
        "notchling secret-request {} --kind token{url} --note {} --reason {}",
        mask::text(entry),
        quote(&format!(
            "{} for the MCP server {}",
            mask::text(key),
            server.shown_name()
        )),
        quote(&format!(
            "the MCP server {} needs it; Notchling Agent was set up from another tool's list",
            server.shown_name()
        ))
    )
}

fn placeholders(server: &mut Server) -> Vec<Need> {
    let name = server.name.clone();
    let snapshot = server.clone();
    let mut needs = Vec::new();
    let mut convert = |map: &mut BTreeMap<String, String>, bearer: bool| {
        for (key, value) in map.iter_mut() {
            let entry = entry_name(&name, key);
            let prefix = if bearer && value.to_ascii_lowercase().starts_with("bearer ") {
                "Bearer "
            } else {
                ""
            };
            *value = format!("{prefix}${{vault:{entry}}}");
            needs.push(Need {
                key: key.clone(),
                request: request_line(&entry, &snapshot, key),
                entry,
            });
        }
    };
    match &mut server.wire {
        Wire::Stdio { env, .. } => convert(env, false),
        Wire::Http { headers, .. } => convert(headers, true),
    }
    needs
}

fn finish(mut server: Server, from: &str) -> Found {
    let needs = placeholders(&mut server);
    Found {
        server,
        from: from.to_string(),
        needs,
    }
}

fn from_json(doc: &Value, label: &str, import: &mut Import) {
    let loaded = config::parse_servers(doc, Origin::Home, label);
    import.warnings.extend(loaded.warnings);
    for server in loaded.servers {
        let mut server = server;
        server.allow_tools.clear();
        server.deny_tools.clear();
        import.found.push(finish(server, label));
    }
}

fn from_codex(text: &str, label: &str, import: &mut Import) {
    let doc: toml::Table = match text.parse() {
        Ok(doc) => doc,
        Err(e) => {
            import
                .warnings
                .push(format!("{label} isn't valid TOML: {}", e.message()));
            return;
        }
    };
    let Some(table) = doc.get("mcp_servers").and_then(toml::Value::as_table) else {
        return;
    };
    for (name, value) in table {
        let Some(entry) = value.as_table() else {
            continue;
        };
        let mut object = serde_json::Map::new();
        for key in ["command", "url"] {
            if let Some(v) = entry.get(key).and_then(toml::Value::as_str) {
                object.insert(key.into(), json!(v));
            }
        }
        if let Some(list) = entry.get("args").and_then(toml::Value::as_array) {
            object.insert(
                "args".into(),
                json!(list
                    .iter()
                    .filter_map(toml::Value::as_str)
                    .collect::<Vec<_>>()),
            );
        }
        let keys = |field: &str| -> Vec<String> {
            entry
                .get(field)
                .and_then(toml::Value::as_table)
                .map(|t| t.keys().cloned().collect())
                .unwrap_or_default()
        };
        let env: BTreeMap<String, String> = keys("env")
            .into_iter()
            .map(|k| (k, String::new()))
            .collect();
        if !env.is_empty() {
            object.insert("env".into(), json!(env));
        }
        let mut headers: BTreeMap<String, String> = keys("http_headers")
            .into_iter()
            .map(|k| (k, String::new()))
            .collect();
        if entry
            .get("bearer_token_env_var")
            .and_then(toml::Value::as_str)
            .is_some()
        {
            headers.insert("Authorization".into(), "Bearer x".into());
        }
        if !headers.is_empty() {
            object.insert("headers".into(), json!(headers));
        }
        match config::parse_server(name, &Value::Object(object), Origin::Home) {
            Ok(server) => import.found.push(finish(server, label)),
            Err(message) => import.warnings.push(format!(
                "{label}: MCP server {}: {message}.",
                mask::text(name)
            )),
        }
    }
}

const SMALL: u64 = 1024 * 1024;
const BIG: u64 = 64 * 1024 * 1024;

fn read_text(path: &Path, max: u64, import: &mut Import) -> Option<String> {
    match std::fs::metadata(path) {
        Ok(m) if m.is_file() && m.len() <= max => std::fs::read_to_string(path)
            .map_err(|e| {
                import
                    .warnings
                    .push(format!("Couldn't read {}: {e}.", path.display()))
            })
            .ok(),
        Ok(_) => {
            import.warnings.push(format!(
                "{} must be a regular file under {} MiB.",
                path.display(),
                max / SMALL
            ));
            None
        }
        Err(_) => None,
    }
}

fn json_file(path: &Path, label: &str, import: &mut Import) {
    let Some(text) = read_text(path, SMALL, import) else {
        return;
    };
    match serde_json::from_str::<Value>(&text) {
        Ok(doc) => from_json(&doc, label, import),
        Err(e) => import
            .warnings
            .push(format!("{} isn't valid JSON: {e}", path.display())),
    }
}

pub fn paths(source: Source, user_home: &Path, folder: Option<&Path>) -> Vec<PathBuf> {
    match source {
        Source::Claude => {
            let mut list = vec![user_home.join(".claude.json")];
            if let Some(folder) = folder {
                list.push(folder.join(".mcp.json"));
            }
            list
        }
        Source::Codex => vec![user_home.join(".codex").join("config.toml")],
        Source::Antigravity => vec![user_home
            .join(".gemini")
            .join("antigravity")
            .join("mcp_config.json")],
    }
}

fn project_servers(doc: &Value, folder: &Path) -> Option<Value> {
    let projects = doc.get("projects")?.as_object()?;
    let mut keys = vec![folder.display().to_string()];
    if let Ok(real) = folder.canonicalize() {
        keys.push(real.display().to_string());
    }
    keys.iter()
        .find_map(|key| projects.get(key))
        .and_then(|project| project.get("mcpServers"))
        .filter(|servers| servers.is_object())
        .cloned()
}

pub fn read(source: Source, user_home: &Path, folder: Option<&Path>) -> Import {
    let mut import = Import::default();
    let mut global: Option<(Value, String)> = None;
    for path in paths(source, user_home, folder) {
        let label = path.display().to_string();
        match source {
            Source::Codex => {
                if let Some(text) = read_text(&path, SMALL, &mut import) {
                    from_codex(&text, &label, &mut import);
                }
            }
            Source::Claude if path.file_name().is_some_and(|n| n == ".claude.json") => {
                let Some(text) = read_text(&path, BIG, &mut import) else {
                    continue;
                };
                match serde_json::from_str::<Value>(&text) {
                    Ok(doc) => {
                        if let Some(project) = folder.and_then(|f| project_servers(&doc, f)) {
                            from_json(&json!({"mcpServers": project}), &label, &mut import);
                        }
                        let only = json!({"mcpServers": doc.get("mcpServers").cloned()
                            .unwrap_or_else(|| json!({}))});
                        global = Some((only, label.clone()));
                    }
                    Err(_) => import
                        .warnings
                        .push(format!("{} isn't valid JSON.", path.display())),
                }
            }
            _ => json_file(&path, &label, &mut import),
        }
    }
    if let Some((doc, label)) = global {
        let mut later = Import::default();
        from_json(&doc, &label, &mut later);
        import.warnings.extend(later.warnings);
        for item in later.found {
            if !import
                .found
                .iter()
                .any(|f| f.server.name == item.server.name)
            {
                import.found.push(item);
            }
        }
    }
    let mut seen: Vec<String> = Vec::new();
    import.found.retain(|f| {
        if seen.contains(&f.server.name) {
            false
        } else {
            seen.push(f.server.name.clone());
            true
        }
    });
    import
}
