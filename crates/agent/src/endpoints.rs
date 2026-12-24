use crate::catalog::{probe, ProbeReport, ToolSupport};
use crate::provider::{Provider, ProviderError};
use notchling_engine::vault::entry::{default_vars, valid_name, Kind};
use serde::{Deserialize, Serialize};
use std::path::Path;
use std::sync::atomic::AtomicBool;
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

pub const FILE: &str = "agent-endpoints.json";
pub const VERSION: u32 = 1;
pub const MAX_NAME: usize = 56;
pub const MAX_MODELS: usize = 1000;
pub const MAX_NAMED: usize = 20;
const MODEL_NAME_MAX: usize = 120;
pub const ENTRY_PREFIX: &str = "agent-";
pub const RESERVED: &str = "local";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Preset {
    pub name: &'static str,
    pub url: &'static str,
    pub keyless: bool,
}

pub const PRESETS: [Preset; 6] = [
    Preset {
        name: "ollama",
        url: "http://localhost:11434/v1",
        keyless: true,
    },
    Preset {
        name: "lmstudio",
        url: "http://localhost:1234/v1",
        keyless: true,
    },
    Preset {
        name: "openrouter",
        url: "https://openrouter.ai/api/v1",
        keyless: false,
    },
    Preset {
        name: "deepseek",
        url: "https://api.deepseek.com/v1",
        keyless: false,
    },
    Preset {
        name: "minimax",
        url: "https://api.minimax.io/v1",
        keyless: false,
    },
    Preset {
        name: "custom",
        url: "",
        keyless: false,
    },
];

pub fn preset(name: &str) -> Option<Preset> {
    let id = name.trim().to_lowercase();
    PRESETS.iter().copied().find(|p| p.name == id)
}

pub fn preset_names() -> Vec<&'static str> {
    PRESETS.iter().map(|p| p.name).collect()
}

pub fn check_name(name: &str) -> Result<String, String> {
    let name = name.trim();
    if name.len() > MAX_NAME {
        return Err(format!(
            "An endpoint name is at most {MAX_NAME} characters."
        ));
    }
    if !valid_name(name) {
        return Err(
            "An endpoint name starts with a letter and has only letters, digits, - _ and . in it."
                .into(),
        );
    }
    let id = name.to_lowercase();
    if id == RESERVED {
        return Err(format!(
            "{RESERVED} is kept for --base-url: pick another name."
        ));
    }
    Ok(id)
}

pub fn entry_name(name: &str) -> String {
    format!("{ENTRY_PREFIX}{}", name.to_lowercase())
}

pub fn entry_var(entry: &str) -> String {
    default_vars(entry, Kind::Token).1
}

pub fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Probe {
    pub ok: bool,
    pub reachable: bool,
    #[serde(default)]
    pub model: Option<String>,
    #[serde(default)]
    pub tools: Option<String>,
    #[serde(default)]
    pub context: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    #[serde(default)]
    pub at: u64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Saved {
    pub name: String,
    pub preset: String,
    pub url: String,
    #[serde(default)]
    pub entry: Option<String>,
    #[serde(default)]
    pub owned: bool,
    #[serde(default)]
    pub models: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub named: Vec<String>,
    #[serde(default)]
    pub probe: Option<Probe>,
    #[serde(default)]
    pub updated: u64,
}

impl Saved {
    pub fn new(name: &str, preset: &str, url: &str) -> Saved {
        Saved {
            name: name.to_lowercase(),
            preset: preset.to_string(),
            url: url.to_string(),
            entry: None,
            owned: false,
            models: Vec::new(),
            named: Vec::new(),
            probe: None,
            updated: now(),
        }
    }

    pub fn keyless(&self) -> bool {
        self.entry.is_none()
    }

    pub fn host(&self) -> String {
        notchling_engine::providers::http_stream::Url::parse(&self.url)
            .map(|u| u.host)
            .unwrap_or_default()
    }

    pub fn offered(&self) -> Vec<String> {
        self.named
            .iter()
            .filter(|model| !self.models.contains(model))
            .chain(&self.models)
            .cloned()
            .collect()
    }

    pub fn learn(&mut self, report: &TestReport) {
        if !report.models.is_empty() {
            self.models = report.models.clone();
        }
        self.probe = Some(report.probe.clone());
        let (Some(model), Some(served)) = (&report.probe.model, report.serves) else {
            return;
        };
        self.named.retain(|known| known != model);
        if served && !self.models.contains(model) {
            self.named.insert(0, model.clone());
            self.named.truncate(MAX_NAMED);
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Registry {
    pub version: u32,
    pub endpoints: Vec<Saved>,
}

impl Default for Registry {
    fn default() -> Registry {
        Registry {
            version: VERSION,
            endpoints: Vec::new(),
        }
    }
}

impl Registry {
    pub fn load(path: &Path) -> Result<Registry, String> {
        let text = match std::fs::read_to_string(path) {
            Ok(t) => t,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Registry::default()),
            Err(e) => {
                return Err(format!(
                    "The endpoint list {} can't be read: {e}",
                    path.display()
                ))
            }
        };
        let registry: Registry = serde_json::from_str(&text).map_err(|e| {
            format!(
                "The endpoint list {} is damaged ({e}): fix or remove it.",
                path.display()
            )
        })?;
        if registry.version > VERSION {
            return Err(format!(
                "The endpoint list {} comes from a newer Notchling.",
                path.display()
            ));
        }
        Ok(registry)
    }

    pub fn save(&self, path: &Path) -> Result<(), String> {
        let fail =
            |e: std::io::Error| format!("The endpoint list {} can't be saved: {e}", path.display());
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(fail)?;
        }
        let body = serde_json::to_string_pretty(self).map_err(|e| e.to_string())?;
        let tmp = path.with_extension(format!("json.tmp{}", std::process::id()));
        write_private(&tmp, body.as_bytes()).map_err(fail)?;
        std::fs::rename(&tmp, path).map_err(|e| {
            let _ = std::fs::remove_file(&tmp);
            fail(e)
        })
    }

    pub fn get(&self, name: &str) -> Option<&Saved> {
        let id = name.trim().to_lowercase();
        self.endpoints.iter().find(|s| s.name == id)
    }

    pub fn upsert(&mut self, mut saved: Saved) {
        saved.name = saved.name.to_lowercase();
        saved.models.truncate(MAX_MODELS);
        saved.named.truncate(MAX_NAMED);
        match self.endpoints.iter_mut().find(|s| s.name == saved.name) {
            Some(slot) => *slot = saved,
            None => self.endpoints.push(saved),
        }
        self.endpoints.sort_by(|a, b| a.name.cmp(&b.name));
    }

    pub fn remove(&mut self, name: &str) -> Option<Saved> {
        let id = name.trim().to_lowercase();
        let at = self.endpoints.iter().position(|s| s.name == id)?;
        Some(self.endpoints.remove(at))
    }
}

#[cfg(unix)]
fn write_private(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    use std::io::Write;
    use std::os::unix::fs::OpenOptionsExt;
    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(0o600)
        .open(path)?;
    file.write_all(bytes)?;
    file.sync_all()
}

#[cfg(not(unix))]
fn write_private(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    std::fs::write(path, bytes)
}

#[derive(Clone, Debug, PartialEq)]
pub struct TestReport {
    pub probe: Probe,
    pub models: Vec<String>,
    pub serves: Option<bool>,
}

pub fn names_a_model(text: &str) -> bool {
    !text.is_empty()
        && text.len() <= MODEL_NAME_MAX
        && text.chars().all(|c| !c.is_control() && !c.is_whitespace())
}

fn serves(outcome: &Result<ProbeReport, ProviderError>) -> Option<bool> {
    match outcome {
        Ok(_) => Some(true),
        Err(ProviderError::Status {
            code: 402 | 429, ..
        }) => Some(true),
        Err(ProviderError::Status { code: 404, .. }) => Some(false),
        Err(_) => None,
    }
}

fn has_no_list(error: &ProviderError) -> bool {
    matches!(
        error,
        ProviderError::Status {
            code: 404 | 405 | 501,
            ..
        }
    )
}

pub fn test(provider: &dyn Provider, model: Option<&str>, cancel: &Arc<AtomicBool>) -> TestReport {
    let at = now();
    let listed = match provider.models(cancel) {
        Ok(list) => list,
        Err(e) if model.is_some() && has_no_list(&e) => Vec::new(),
        Err(e) => {
            return TestReport {
                probe: Probe {
                    ok: false,
                    reachable: false,
                    model: None,
                    tools: None,
                    context: None,
                    error: Some(e.to_string()),
                    at,
                },
                models: Vec::new(),
                serves: None,
            }
        }
    };
    let models: Vec<String> = listed
        .iter()
        .map(|m| m.id.clone())
        .take(MAX_MODELS)
        .collect();
    let Some(chosen) = model
        .map(str::to_string)
        .or_else(|| models.first().cloned())
    else {
        return TestReport {
            probe: Probe {
                ok: false,
                reachable: true,
                model: None,
                tools: None,
                context: None,
                error: Some("The endpoint lists no models: name one with --model.".into()),
                at,
            },
            models,
            serves: None,
        };
    };
    let outcome = probe(provider, &chosen, cancel);
    let serves = serves(&outcome);
    let probe = match outcome {
        Ok(report) => Probe {
            ok: true,
            reachable: true,
            model: Some(chosen),
            tools: Some(report.tools.name().to_string()),
            context: report.context,
            error: (report.tools == ToolSupport::Off)
                .then(|| report.note.clone())
                .flatten(),
            at,
        },
        Err(e) => Probe {
            ok: false,
            reachable: true,
            model: Some(chosen),
            tools: None,
            context: None,
            error: Some(e.to_string()),
            at,
        },
    };
    TestReport {
        probe,
        models,
        serves,
    }
}

#[cfg(test)]
#[path = "endpoints_tests.rs"]
mod tests;
