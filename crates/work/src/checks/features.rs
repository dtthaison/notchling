use serde::Serialize;
use serde_json::{Map, Value};
use std::path::Path;

use super::config::sha256_hex;
use super::files::{probe_strict, Probe, LINK};
use super::write_under::{write_under, WriteFail};

pub const FEATURES_PATH: &str = ".notchling/features.json";
const FEATURES_DIR: &str = ".notchling";
const FEATURES_NAME: &str = "features.json";
pub const VERSION: u64 = 1;
pub const MAX_BYTES: usize = 64 * 1024;
const PROBE_CAP: usize = 1024 * 1024;
pub const MAX_FEATURES: usize = 200;
pub const MAX_SURFACES: usize = 12;
pub const MAX_ENTRY_POINTS: usize = 24;
pub const MAX_JOURNEYS: usize = 24;
pub const MAX_STEPS: usize = 40;
pub const MAX_TARGETS: usize = 8;
pub const MAX_ID: usize = 64;
pub const MAX_TEXT: usize = 200;
pub const TEST_KIND: &str = "test";

const TOP_KEYS: &[&str] = &["version", "targets", "features"];
const TARGET_KEYS: &[&str] = &["id", "kind", "url", "note"];
const FEATURE_KEYS: &[&str] = &[
    "id",
    "title",
    "surfaces",
    "entryPoints",
    "journeys",
    "driver",
    "target",
];
const JOURNEY_KEYS: &[&str] = &["id", "title", "steps"];

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Target {
    pub id: String,
    pub kind: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Journey {
    pub id: String,
    pub title: String,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub steps: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Feature {
    pub id: String,
    pub title: String,
    pub surfaces: Vec<String>,
    pub entry_points: Vec<String>,
    pub journeys: Vec<Journey>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub driver: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub target: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FeaturesFile {
    pub version: u64,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub targets: Vec<Target>,
    pub features: Vec<Feature>,
}

impl Default for FeaturesFile {
    fn default() -> FeaturesFile {
        FeaturesFile {
            version: VERSION,
            targets: Vec::new(),
            features: Vec::new(),
        }
    }
}

impl FeaturesFile {
    pub fn journey_count(&self) -> usize {
        self.features.iter().map(|f| f.journeys.len()).sum()
    }

    pub fn to_bytes(&self) -> Vec<u8> {
        let mut bytes = serde_json::to_vec_pretty(self).unwrap_or_default();
        bytes.push(b'\n');
        bytes
    }
}

pub fn is_id(text: &str) -> bool {
    !text.is_empty()
        && text.len() <= MAX_ID
        && text
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-' || b == b'.')
        && !text.starts_with(['-', '.'])
}

fn object<'a>(value: &'a Value, at: &str) -> Result<&'a Map<String, Value>, String> {
    value
        .as_object()
        .ok_or_else(|| format!("{at} must be an object"))
}

fn strict(map: &Map<String, Value>, known: &[&str], at: &str) -> Result<(), String> {
    match map.keys().find(|k| !known.contains(&k.as_str())) {
        Some(key) if at.is_empty() => Err(format!("{key} is not a known key")),
        Some(key) => Err(format!("{at}.{key} is not a known key")),
        None => Ok(()),
    }
}

fn id_of(map: &Map<String, Value>, at: &str) -> Result<String, String> {
    map.get("id")
        .and_then(Value::as_str)
        .filter(|s| is_id(s))
        .map(str::to_string)
        .ok_or_else(|| {
            format!("{at}.id must be 1 to {MAX_ID} lowercase letters, digits, dots or dashes")
        })
}

fn text(value: &Value, at: &str) -> Result<String, String> {
    let Some(s) = value.as_str() else {
        return Err(format!("{at} must be text"));
    };
    let trimmed = s.trim();
    if trimmed.is_empty() {
        return Err(format!("{at} must not be empty"));
    }
    if trimmed.chars().count() > MAX_TEXT {
        return Err(format!("{at} is over {MAX_TEXT} characters"));
    }
    if trimmed.chars().any(char::is_control) {
        return Err(format!("{at} has a control character"));
    }
    if s.chars().any(hidden) {
        return Err(format!(
            "{at} has an invisible, direction-changing or non-ASCII space character"
        ));
    }
    Ok(trimmed.to_string())
}

pub fn hidden(c: char) -> bool {
    (c.is_whitespace() && !c.is_ascii())
        || matches!(
            c,
            '\u{00AD}'
                | '\u{034F}'
                | '\u{061C}'
                | '\u{115F}'
                | '\u{1160}'
                | '\u{17B4}'
                | '\u{17B5}'
                | '\u{180B}'..='\u{180F}'
                | '\u{200B}'..='\u{200F}'
                | '\u{202A}'..='\u{202E}'
                | '\u{2060}'..='\u{206F}'
                | '\u{3164}'
                | '\u{FE00}'..='\u{FE0F}'
                | '\u{FEFF}'
                | '\u{FFA0}'
                | '\u{FFF0}'..='\u{FFFB}'
                | '\u{1BCA0}'..='\u{1BCA3}'
                | '\u{1D173}'..='\u{1D17A}'
                | '\u{E0000}'..='\u{E0FFF}'
        )
}

fn required_text(map: &Map<String, Value>, key: &str, at: &str) -> Result<String, String> {
    match map.get(key) {
        Some(v) => text(v, &format!("{at}.{key}")),
        None => Err(format!("{at}.{key} is missing")),
    }
}

fn optional_text(map: &Map<String, Value>, key: &str, at: &str) -> Result<Option<String>, String> {
    match map.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(v) => text(v, &format!("{at}.{key}")).map(Some),
    }
}

fn list(
    map: &Map<String, Value>,
    key: &str,
    at: &str,
    max: usize,
    each: &dyn Fn(&Value, &str) -> Result<String, String>,
) -> Result<Vec<String>, String> {
    let Some(value) = map.get(key).filter(|v| !v.is_null()) else {
        return Ok(Vec::new());
    };
    let Some(items) = value.as_array() else {
        return Err(format!("{at}.{key} must be a list"));
    };
    if items.len() > max {
        return Err(format!("{at}.{key} has more than {max} entries"));
    }
    let mut out: Vec<String> = Vec::new();
    for (i, item) in items.iter().enumerate() {
        let one = each(item, &format!("{at}.{key}[{i}]"))?;
        if out.contains(&one) {
            return Err(format!("{at}.{key}[{i}] is listed twice"));
        }
        out.push(one);
    }
    Ok(out)
}

fn slug(value: &Value, at: &str) -> Result<String, String> {
    value
        .as_str()
        .filter(|s| is_id(s))
        .map(str::to_string)
        .ok_or_else(|| format!("{at} must be a short lowercase name"))
}

const TEST_LABELS: &[&str] = &[
    "dev", "test", "qa", "staging", "stage", "preview", "sandbox",
];
const TEST_SUFFIXES: &[&str] = &[".localhost", ".test"];

pub fn host_of(url: &str) -> Option<String> {
    let rest = url
        .strip_prefix("http://")
        .or_else(|| url.strip_prefix("https://"))?;
    let authority = rest.split(['/', '\\', '?', '#']).next().unwrap_or_default();
    let host_port = authority.rsplit('@').next().unwrap_or_default();
    let host = if host_port.starts_with('[') {
        let end = host_port.find(']')?;
        let after = &host_port[end + 1..];
        if !(after.is_empty() || after.starts_with(':')) {
            return None;
        }
        &host_port[..=end]
    } else {
        host_port.split(':').next().unwrap_or_default()
    };
    let host = host.trim_end_matches('.').to_ascii_lowercase();
    (!host.is_empty()).then_some(host)
}

pub fn is_test_host(host: &str) -> bool {
    if matches!(host, "localhost" | "127.0.0.1" | "[::1]") {
        return true;
    }
    if !host
        .bytes()
        .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'.' || b == b'-')
    {
        return false;
    }
    let labels: Vec<&str> = host.split('.').collect();
    if labels.iter().any(|l| l.is_empty()) {
        return false;
    }
    if labels.last().is_some_and(|l| l.len() < 2) {
        return false;
    }
    if TEST_SUFFIXES.iter().any(|s| host.ends_with(s)) {
        return true;
    }
    labels.len() >= 3 && TEST_LABELS.contains(&labels[0])
}

fn test_url(url: &str, at: &str) -> Result<(), String> {
    if !(url.starts_with("http://") || url.starts_with("https://")) {
        return Err(format!("{at} must start with http:// or https://"));
    }
    if url.contains('\\') {
        return Err(format!("{at} must not contain a backslash"));
    }
    let Some(host) = host_of(url) else {
        return Err(format!("{at} has no host"));
    };
    if is_test_host(&host) {
        return Ok(());
    }
    Err(format!(
        "{at} points at {host}, which is not a test host. Use localhost, 127.0.0.1, [::1], a .localhost or .test name, or a name of at least three labels whose first label is dev, test, qa, staging, stage, preview or sandbox (dev.example.com, not dev.com). Host names use only a-z, 0-9, dots and dashes"
    ))
}

fn parse_target(value: &Value, at: &str) -> Result<Target, String> {
    let map = object(value, at)?;
    strict(map, TARGET_KEYS, at)?;
    let id = id_of(map, at)?;
    let kind = required_text(map, "kind", at)?;
    if kind != TEST_KIND {
        return Err(format!(
            "{at}.kind must be \"{TEST_KIND}\": walkthroughs run only against test targets"
        ));
    }
    let url = optional_text(map, "url", at)?;
    if let Some(url) = &url {
        test_url(url, &format!("{at}.url"))?;
    }
    Ok(Target {
        id,
        kind,
        url,
        note: optional_text(map, "note", at)?,
    })
}

fn parse_journey(value: &Value, at: &str) -> Result<Journey, String> {
    let map = object(value, at)?;
    strict(map, JOURNEY_KEYS, at)?;
    let steps = match map.get("steps").filter(|v| !v.is_null()) {
        None => Vec::new(),
        Some(Value::Array(items)) if items.len() <= MAX_STEPS => items
            .iter()
            .enumerate()
            .map(|(i, v)| text(v, &format!("{at}.steps[{i}]")))
            .collect::<Result<Vec<_>, _>>()?,
        Some(Value::Array(_)) => return Err(format!("{at}.steps has more than {MAX_STEPS} steps")),
        Some(_) => return Err(format!("{at}.steps must be a list")),
    };
    Ok(Journey {
        id: id_of(map, at)?,
        title: required_text(map, "title", at)?,
        steps,
    })
}

fn parse_feature(value: &Value, at: &str, targets: &[Target]) -> Result<Feature, String> {
    let map = object(value, at)?;
    strict(map, FEATURE_KEYS, at)?;
    let id = id_of(map, at)?;
    let title = required_text(map, "title", at)?;
    let surfaces = list(map, "surfaces", at, MAX_SURFACES, &slug)?;
    let entry_points = list(map, "entryPoints", at, MAX_ENTRY_POINTS, &text)?;
    let Some(raw) = map.get("journeys") else {
        return Err(format!("{at}.journeys is missing"));
    };
    let Some(items) = raw.as_array() else {
        return Err(format!("{at}.journeys must be a list"));
    };
    if items.is_empty() {
        return Err(format!("{at}.journeys needs at least one journey to walk"));
    }
    if items.len() > MAX_JOURNEYS {
        return Err(format!(
            "{at}.journeys has more than {MAX_JOURNEYS} journeys"
        ));
    }
    let mut journeys: Vec<Journey> = Vec::new();
    for (i, item) in items.iter().enumerate() {
        let journey = parse_journey(item, &format!("{at}.journeys[{i}]"))?;
        if journeys.iter().any(|j| j.id == journey.id) {
            return Err(format!(
                "{at}.journeys[{i}].id {} is used twice",
                journey.id
            ));
        }
        journeys.push(journey);
    }
    let driver = match map.get("driver").filter(|v| !v.is_null()) {
        None => None,
        Some(v) => Some(slug(v, &format!("{at}.driver"))?),
    };
    let target = match map.get("target").filter(|v| !v.is_null()) {
        None => None,
        Some(v) => {
            let name = slug(v, &format!("{at}.target"))?;
            if !targets.iter().any(|t| t.id == name) {
                return Err(format!("{at}.target {name} is not one of the targets"));
            }
            Some(name)
        }
    };
    Ok(Feature {
        id,
        title,
        surfaces,
        entry_points,
        journeys,
        driver,
        target,
    })
}

pub fn parse_value(value: &Value) -> Result<FeaturesFile, String> {
    let map = object(value, "the file")?;
    strict(map, TOP_KEYS, "")?;
    match map.get("version").and_then(Value::as_u64) {
        Some(VERSION) => {}
        Some(other) => {
            return Err(format!(
                "version {other} is not known; this Notchling reads version {VERSION}"
            ))
        }
        None => return Err(format!("version is missing; use {VERSION}")),
    }
    let mut targets: Vec<Target> = Vec::new();
    if let Some(raw) = map.get("targets").filter(|v| !v.is_null()) {
        let Some(items) = raw.as_array() else {
            return Err("targets must be a list".to_string());
        };
        if items.len() > MAX_TARGETS {
            return Err(format!("targets has more than {MAX_TARGETS} entries"));
        }
        for (i, item) in items.iter().enumerate() {
            let target = parse_target(item, &format!("targets[{i}]"))?;
            if targets.iter().any(|t| t.id == target.id) {
                return Err(format!("targets[{i}].id {} is used twice", target.id));
            }
            targets.push(target);
        }
    }
    let Some(raw) = map.get("features") else {
        return Err("features is missing".to_string());
    };
    let Some(items) = raw.as_array() else {
        return Err("features must be a list".to_string());
    };
    if items.is_empty() {
        return Err("features needs at least one feature to walk".to_string());
    }
    if items.len() > MAX_FEATURES {
        return Err(format!("features has more than {MAX_FEATURES} entries"));
    }
    let mut features: Vec<Feature> = Vec::new();
    for (i, item) in items.iter().enumerate() {
        let feature = parse_feature(item, &format!("features[{i}]"), &targets)?;
        if features.iter().any(|f| f.id == feature.id) {
            return Err(format!("features[{i}].id {} is used twice", feature.id));
        }
        features.push(feature);
    }
    Ok(FeaturesFile {
        version: VERSION,
        targets,
        features,
    })
}

pub fn parse(bytes: &[u8]) -> Result<FeaturesFile, String> {
    if bytes.len() > MAX_BYTES {
        return Err(format!("the file is over {} KiB", MAX_BYTES / 1024));
    }
    let text = std::str::from_utf8(bytes).map_err(|_| "the file is not UTF-8".to_string())?;
    let value: Value =
        serde_json::from_str(text).map_err(|e| format!("the file is not JSON: {e}"))?;
    parse_value(&value)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Loaded {
    pub found: bool,
    pub link: bool,
    pub sha256: Option<String>,
    pub file: Option<FeaturesFile>,
    pub error: Option<String>,
}

impl Loaded {
    pub fn valid(&self) -> bool {
        self.file.is_some()
    }

    pub fn blocked(&self) -> bool {
        self.found && self.sha256.is_none()
    }
}

fn unreadable(link: bool, error: String) -> Loaded {
    Loaded {
        found: true,
        link,
        sha256: None,
        file: None,
        error: Some(error),
    }
}

pub fn load_from(probe: Probe) -> Loaded {
    match probe {
        Probe::Missing => Loaded {
            found: false,
            link: false,
            sha256: None,
            file: None,
            error: None,
        },
        Probe::Folder => unreadable(false, format!("{FEATURES_PATH} is a folder")),
        Probe::Refused(why) => unreadable(why == LINK, format!("{FEATURES_PATH} {why}")),
        Probe::File(bytes) => {
            let sha256 = Some(sha256_hex(&bytes));
            let (file, error) = match parse(&bytes) {
                Ok(file) => (Some(file), None),
                Err(e) => (None, Some(e)),
            };
            Loaded {
                found: true,
                link: false,
                sha256,
                file,
                error,
            }
        }
    }
}

pub fn load(root: &Path) -> Loaded {
    load_from(probe_strict(root, FEATURES_PATH, PROBE_CAP))
}

pub fn save(root: &Path, bytes: &[u8]) -> Result<(), WriteFail> {
    write_under(root, &[FEATURES_DIR], FEATURES_NAME, bytes)
}
