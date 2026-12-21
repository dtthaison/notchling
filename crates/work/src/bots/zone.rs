use regex::Regex;
use serde::Deserialize;
use std::path::Path;

pub const ZONES_FILE: &str = "tools/guard/zones.json";
pub const MAX_ZONE_FILE: u64 = 256 * 1024;
const MAX_GLOBS: usize = 500;
const MAX_GLOB: usize = 300;

#[derive(Deserialize)]
struct RawZones {
    auto: Vec<String>,
    #[serde(default)]
    new_files_only: Vec<String>,
}

struct Glob {
    negate: bool,
    regex: Regex,
}

pub struct Zones {
    auto: Vec<Glob>,
    new_files_only: Vec<Glob>,
}

pub fn glob_pattern(glob: &str) -> String {
    let mut out = String::new();
    let mut rest = glob;
    while !rest.is_empty() {
        if let Some(after) = rest.strip_prefix("**/") {
            out.push_str("(?:.*/)?");
            rest = after;
        } else if let Some(after) = rest.strip_prefix("**") {
            out.push_str(".*");
            rest = after;
        } else if let Some(after) = rest.strip_prefix('*') {
            out.push_str("[^/]*");
            rest = after;
        } else if let Some(after) = rest.strip_prefix('?') {
            out.push_str("[^/]");
            rest = after;
        } else {
            let mut chars = rest.chars();
            let c = chars.next().unwrap_or_default();
            out.push_str(&regex::escape(&c.to_string()));
            rest = chars.as_str();
        }
    }
    format!("^{out}$")
}

fn compile(globs: &[String], fold: bool) -> Option<Vec<Glob>> {
    if globs.len() > MAX_GLOBS {
        return None;
    }
    globs
        .iter()
        .map(|g| {
            if g.len() > MAX_GLOB {
                return None;
            }
            let (negate, body) = match g.strip_prefix('!') {
                Some(rest) => (true, rest),
                None => (false, g.as_str()),
            };
            let body = if fold {
                body.to_lowercase()
            } else {
                body.to_string()
            };
            let regex = Regex::new(&glob_pattern(&body)).ok()?;
            Some(Glob { negate, regex })
        })
        .collect()
}

fn matches(globs: &[Glob], path: &str) -> bool {
    let mut inside = false;
    for g in globs {
        if g.regex.is_match(path) {
            inside = !g.negate;
        }
    }
    inside
}

pub struct ZoneSet {
    real: Zones,
    folded: Zones,
}

impl ZoneSet {
    pub fn parse(text: &str) -> Option<ZoneSet> {
        let raw: RawZones = serde_json::from_str(text).ok()?;
        Some(ZoneSet {
            real: Zones {
                auto: compile(&raw.auto, false)?,
                new_files_only: compile(&raw.new_files_only, false)?,
            },
            folded: Zones {
                auto: compile(&raw.auto, true)?,
                new_files_only: compile(&raw.new_files_only, true)?,
            },
        })
    }

    pub fn load(root: &Path) -> Option<ZoneSet> {
        use std::io::Read;
        let file = std::fs::File::open(root.join(ZONES_FILE)).ok()?;
        let mut text = String::new();
        file.take(MAX_ZONE_FILE + 1)
            .read_to_string(&mut text)
            .ok()?;
        if text.len() as u64 > MAX_ZONE_FILE {
            return None;
        }
        ZoneSet::parse(&text)
    }

    pub fn in_zone(&self, path: &str) -> bool {
        matches(&self.real.auto, path)
    }

    pub fn new_file_ok(&self, path: &str) -> bool {
        matches(&self.real.new_files_only, path)
    }

    fn allows(&self, path: &str, adds: bool) -> bool {
        if !path.is_ascii() {
            return false;
        }
        let real = self.in_zone(path) || (adds && self.new_file_ok(path));
        let low = path.to_lowercase();
        let folded = matches(&self.folded.auto, &low)
            || (adds && matches(&self.folded.new_files_only, &low));
        real && folded
    }
}

pub fn protected(zones: Option<&ZoneSet>, existing: &[&str], adds: &[&str]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let all = existing
        .iter()
        .map(|p| (*p, false))
        .chain(adds.iter().map(|p| (*p, true)));
    for (path, is_add) in all {
        let allowed = zones.is_some_and(|z| z.allows(path, is_add));
        if !allowed && !out.iter().any(|p| p == path) {
            out.push(path.to_string());
        }
    }
    out
}
