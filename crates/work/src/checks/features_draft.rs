use serde::Serialize;

use super::detect::matches;
use super::features::{
    hidden, is_id, Feature, FeaturesFile, Journey, MAX_ENTRY_POINTS, MAX_FEATURES, MAX_ID,
    MAX_SURFACES, MAX_TEXT,
};
use super::files::{Files, MAX_READ};
use super::packages::{base, is_fixture};

pub const MAP_PATTERNS: &str = "*feature-map.md|*feature_map.md|/FEATURES.md";
pub const README_PATTERNS: &str = "/README.md|/readme.md|/Readme.md|/README";
pub const MAX_MAPS: usize = 4;
pub const MAX_ROUTES: usize = 120;
const MAIN_JOURNEY: &str = "main";
const WEB: &str = "web";

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Draft {
    pub file: FeaturesFile,
    pub sources: Vec<String>,
}

pub fn slugify(text: &str) -> Option<String> {
    let mut out = String::new();
    for c in text.chars() {
        let c = c.to_ascii_lowercase();
        if c.is_ascii_lowercase() || c.is_ascii_digit() {
            out.push(c);
        } else if !out.is_empty() && !out.ends_with('-') {
            out.push('-');
        }
        if out.len() >= MAX_ID {
            break;
        }
    }
    let out = out.trim_end_matches('-').to_string();
    is_id(&out).then_some(out)
}

fn cut(text: &str) -> String {
    let clean: String = text
        .chars()
        .map(|c| if c.is_control() || hidden(c) { ' ' } else { c })
        .collect();
    let trimmed = clean.split_whitespace().collect::<Vec<_>>().join(" ");
    trimmed
        .chars()
        .take(MAX_TEXT)
        .collect::<String>()
        .trim()
        .to_string()
}

pub fn plain(cell: &str) -> String {
    let mut out = String::new();
    let mut rest = cell;
    while let Some(open) = rest.find('[') {
        out.push_str(&rest[..open]);
        let after = &rest[open + 1..];
        match after.find("](") {
            Some(mid) if after[mid + 2..].contains(')') => {
                out.push_str(&after[..mid]);
                let tail = &after[mid + 2..];
                rest = &tail[tail.find(')').map_or(tail.len(), |i| i + 1)..];
            }
            _ => {
                out.push('[');
                rest = after;
            }
        }
    }
    out.push_str(rest);
    cut(&out
        .replace("**", "")
        .replace(['`', '*'], "")
        .replace("__", ""))
}

fn ticked(cell: &str) -> Vec<String> {
    cell.split('`')
        .skip(1)
        .step_by(2)
        .map(cut)
        .filter(|s| !s.is_empty())
        .collect()
}

fn row_cells(line: &str) -> Option<Vec<String>> {
    let line = line.trim();
    let inner = line.strip_prefix('|')?;
    let inner = inner.strip_suffix('|').unwrap_or(inner);
    Some(inner.split('|').map(|c| c.trim().to_string()).collect())
}

fn is_separator(line: &str) -> bool {
    row_cells(line).is_some_and(|cells| {
        !cells.is_empty()
            && cells.iter().all(|c| {
                let c = c.trim_matches(':');
                !c.is_empty() && c.chars().all(|ch| ch == '-')
            })
    })
}

fn journey(title: &str) -> Journey {
    Journey {
        id: MAIN_JOURNEY.to_string(),
        title: title.to_string(),
        steps: Vec::new(),
    }
}

fn feature(title: &str, surfaces: Vec<String>, entry_points: Vec<String>) -> Option<Feature> {
    let id = slugify(&cut(title))?;
    named(id, title, surfaces, entry_points)
}

fn named(
    id: String,
    title: &str,
    surfaces: Vec<String>,
    entry_points: Vec<String>,
) -> Option<Feature> {
    let title = cut(title);
    if title.is_empty() || !is_id(&id) {
        return None;
    }
    let mut entries: Vec<String> = Vec::new();
    for e in entry_points.iter().map(|e| cut(e)) {
        if !e.is_empty() && !entries.contains(&e) && entries.len() < MAX_ENTRY_POINTS {
            entries.push(e);
        }
    }
    let mut kinds: Vec<String> = Vec::new();
    for s in surfaces {
        if is_id(&s) && !kinds.contains(&s) && kinds.len() < MAX_SURFACES {
            kinds.push(s);
        }
    }
    Some(Feature {
        journeys: vec![journey(&title)],
        id,
        title,
        surfaces: kinds,
        entry_points: entries,
        driver: None,
        target: None,
    })
}

fn column(header: &[String], words: &[&str]) -> Option<usize> {
    header.iter().position(|h| {
        let h = h.to_ascii_lowercase();
        words.iter().any(|w| h.contains(w))
    })
}

pub fn from_feature_map(text: &str) -> Vec<Feature> {
    let lines: Vec<&str> = text.lines().collect();
    let mut out = Vec::new();
    let mut i = 0;
    while i + 1 < lines.len() {
        let (Some(header), true) = (row_cells(lines[i]), is_separator(lines[i + 1])) else {
            i += 1;
            continue;
        };
        let surfaces_at = column(&header, &["surface", "platform"]);
        let entry_at = column(&header, &["entry", "command", "route"]);
        i += 2;
        while let Some(cells) = lines.get(i).and_then(|l| row_cells(l)) {
            i += 1;
            let Some(title) = cells.first().map(|c| plain(c)) else {
                continue;
            };
            let surfaces = surfaces_at
                .and_then(|at| cells.get(at))
                .map(|cell| {
                    plain(cell)
                        .split([',', ';', '/'])
                        .filter_map(slugify)
                        .collect()
                })
                .unwrap_or_default();
            let entries = entry_at
                .and_then(|at| cells.get(at))
                .map(|cell| {
                    let found = ticked(cell);
                    if found.is_empty() {
                        plain(cell).split([',', ';']).map(cut).collect()
                    } else {
                        found
                    }
                })
                .unwrap_or_default();
            out.extend(feature(&title, surfaces, entries));
        }
    }
    out
}

fn heading(line: &str) -> Option<(usize, &str)> {
    let level = line.bytes().take_while(|b| *b == b'#').count();
    if level == 0 || level > 6 {
        return None;
    }
    let rest = line[level..].strip_prefix(' ')?;
    Some((level, rest.trim()))
}

fn bullet_title(item: &str) -> String {
    let item = item.trim();
    if let Some(rest) = item.strip_prefix("**") {
        if let Some(end) = rest.find("**") {
            return plain(&rest[..end]);
        }
    }
    let text = plain(item);
    let end = [": ", " - ", " — ", ". "]
        .iter()
        .filter_map(|sep| text.find(sep))
        .min()
        .unwrap_or(text.len());
    text[..end].trim_end_matches(['.', ':']).trim().to_string()
}

pub fn from_readme(text: &str) -> Vec<Feature> {
    let mut out = Vec::new();
    let mut inside: Option<usize> = None;
    let mut fenced = false;
    for line in text.lines() {
        if line.trim_start().starts_with("```") {
            fenced = !fenced;
            continue;
        }
        if fenced {
            continue;
        }
        if let Some((level, words)) = heading(line) {
            match inside {
                Some(top) if level > top => {
                    out.extend(feature(&plain(words), Vec::new(), Vec::new()));
                }
                _ => {
                    inside = words
                        .to_ascii_lowercase()
                        .contains("feature")
                        .then_some(level);
                }
            }
            continue;
        }
        if inside.is_none() {
            continue;
        }
        let Some(item) = line.strip_prefix("- ").or_else(|| line.strip_prefix("* ")) else {
            continue;
        };
        out.extend(feature(&bullet_title(item), Vec::new(), Vec::new()));
    }
    out
}

fn trim_ext(name: &str) -> &str {
    name.rsplit_once('.').map_or(name, |(stem, _)| stem)
}

fn join_route(parts: &[&str]) -> String {
    let kept: Vec<&str> = parts
        .iter()
        .copied()
        .filter(|p| !(p.starts_with('(') && p.ends_with(')')) && !p.starts_with('@'))
        .collect();
    format!("/{}", kept.join("/"))
}

pub fn route_of(path: &str) -> Option<String> {
    let parts: Vec<&str> = path.split('/').collect();
    let name = base(path);
    if matches!(
        name,
        "page.tsx" | "page.jsx" | "page.ts" | "page.js" | "page.mdx"
    ) {
        let at = parts.iter().rposition(|p| *p == "app")?;
        return Some(join_route(&parts[at + 1..parts.len() - 1]));
    }
    if name == "+page.svelte" {
        let at = parts.windows(2).rposition(|w| w == ["src", "routes"])?;
        return Some(join_route(&parts[at + 2..parts.len() - 1]));
    }
    let at = parts.iter().rposition(|p| *p == "pages")?;
    let ext_ok = [".tsx", ".jsx", ".ts", ".js", ".vue"]
        .iter()
        .any(|e| name.ends_with(e));
    let inner = &parts[at + 1..];
    if !ext_ok || name.starts_with('_') || inner.first() == Some(&"api") {
        return None;
    }
    let mut segs: Vec<&str> = inner[..inner.len() - 1].to_vec();
    let stem = trim_ext(name);
    if stem != "index" {
        segs.push(stem);
    }
    Some(join_route(&segs))
}

pub fn from_routes(paths: &[String]) -> Vec<Feature> {
    let mut routes: Vec<String> = paths
        .iter()
        .filter(|p| !is_fixture(p))
        .filter_map(|p| route_of(p))
        .filter(|r| {
            r.chars().count() <= MAX_TEXT && !r.chars().any(|c| c.is_control() || hidden(c))
        })
        .collect();
    routes.sort();
    routes.dedup();
    routes.truncate(MAX_ROUTES);
    routes
        .iter()
        .filter_map(|route| {
            let id = match slugify(route) {
                Some(s) => slugify(&format!("route-{s}"))?,
                None => "route".to_string(),
            };
            named(id, route, vec![WEB.to_string()], vec![route.clone()])
        })
        .collect()
}

pub fn free_id(id: &str, taken: &[Feature]) -> Option<String> {
    let used = |name: &str| taken.iter().any(|g| g.id == name);
    if !used(id) {
        return Some(id.to_string());
    }
    (2..=MAX_FEATURES + 1).find_map(|n| {
        let tail = format!("-{n}");
        let keep = MAX_ID.saturating_sub(tail.len());
        let base: String = id.chars().take(keep).collect();
        let name = format!("{}{tail}", base.trim_end_matches(['-', '.']));
        (is_id(&name) && !used(&name)).then_some(name)
    })
}

pub fn draft_texts(maps: &[(&str, &str)], readme: Option<(&str, &str)>, paths: &[String]) -> Draft {
    let mut file = FeaturesFile::default();
    let mut sources: Vec<String> = Vec::new();
    let mut add = |found: Vec<Feature>, source: &str, file: &mut FeaturesFile| {
        let mut used = false;
        for mut f in found {
            if file.features.len() >= MAX_FEATURES {
                break;
            }
            let title = f.title.to_ascii_lowercase();
            if file
                .features
                .iter()
                .any(|g| g.title.to_ascii_lowercase() == title)
            {
                continue;
            }
            let Some(id) = free_id(&f.id, &file.features) else {
                continue;
            };
            f.id = id;
            file.features.push(f);
            used = true;
        }
        if used {
            sources.push(source.to_string());
        }
    };
    for (path, text) in maps {
        add(from_feature_map(text), path, &mut file);
    }
    if let Some((path, text)) = readme {
        add(from_readme(text), path, &mut file);
    }
    add(from_routes(paths), "routes", &mut file);
    Draft { file, sources }
}

pub fn draft(files: &dyn Files) -> Draft {
    let paths: Vec<String> = files
        .list()
        .paths
        .into_iter()
        .filter(|p| !is_fixture(p))
        .collect();
    let map_paths: Vec<&String> = paths
        .iter()
        .filter(|p| matches(MAP_PATTERNS, p))
        .take(MAX_MAPS)
        .collect();
    let maps: Vec<(String, String)> = map_paths
        .iter()
        .filter_map(|p| Some((p.to_string(), files.read(p, MAX_READ)?)))
        .collect();
    let readme = paths
        .iter()
        .find(|p| matches(README_PATTERNS, p))
        .and_then(|p| Some((p.clone(), files.read(p, MAX_READ)?)));
    let map_refs: Vec<(&str, &str)> = maps.iter().map(|(p, t)| (p.as_str(), t.as_str())).collect();
    draft_texts(
        &map_refs,
        readme.as_ref().map(|(p, t)| (p.as_str(), t.as_str())),
        &paths,
    )
}
