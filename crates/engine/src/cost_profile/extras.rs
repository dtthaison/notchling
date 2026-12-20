use super::model::{Imported, Profile, ReportLine};

pub const EXTRAS_SOURCE: &str = "notchling-cost.md";

const STRUCTURE: [&str; 5] = [
    "<!--",
    "# Models and work habits",
    "## Your own rules, kept from",
    "| Role |",
    "|---|",
];

fn is_ours(line: &str) -> bool {
    let line = line.trim();
    STRUCTURE.iter().any(|s| line.starts_with(s))
        || (line.starts_with('|') && line.ends_with('|'))
}

pub fn extra_lines(text: &str, profile: &Profile, regenerated: &str) -> Vec<String> {
    let known: Vec<&str> = regenerated.lines().collect();
    let earlier: Vec<&str> = profile
        .imports
        .iter()
        .flat_map(|i| i.kept.iter().map(String::as_str))
        .filter(|l| !l.trim().is_empty())
        .collect();
    let mut out: Vec<String> = Vec::new();
    for line in text.lines() {
        let blank = line.trim().is_empty();
        if !blank && (is_ours(line) || known.contains(&line) || earlier.contains(&line)) {
            continue;
        }
        if blank && out.last().is_none_or(|l| l.trim().is_empty()) {
            continue;
        }
        out.push(line.to_string());
    }
    while out.last().is_some_and(|l| l.trim().is_empty()) {
        out.pop();
    }
    out
}

fn drop_deleted(profile: &mut Profile, text: &str) {
    let present: Vec<&str> = text.lines().collect();
    for slot in profile
        .imports
        .iter_mut()
        .filter(|i| i.source == EXTRAS_SOURCE)
    {
        slot.kept
            .retain(|l| l.trim().is_empty() || present.contains(&l.as_str()));
        let mut tidy: Vec<String> = Vec::new();
        for line in slot.kept.drain(..) {
            if line.trim().is_empty() && tidy.last().is_none_or(|l| l.trim().is_empty()) {
                continue;
            }
            tidy.push(line);
        }
        while tidy.last().is_some_and(|l| l.trim().is_empty()) {
            tidy.pop();
        }
        slot.kept = tidy;
    }
    profile
        .imports
        .retain(|i| i.source != EXTRAS_SOURCE || !i.kept.is_empty());
}

pub fn import_extras(profile: &mut Profile, text: &str, regenerated: &str) -> Vec<String> {
    drop_deleted(profile, text);
    let kept = extra_lines(text, profile, regenerated);
    if kept.iter().all(|l| l.trim().is_empty()) {
        return Vec::new();
    }
    let report: Vec<ReportLine> = kept
        .iter()
        .enumerate()
        .map(|(i, l)| ReportLine {
            number: i + 1,
            text: l.clone(),
            fate: "kept".to_string(),
        })
        .collect();
    match profile
        .imports
        .iter_mut()
        .find(|i| i.source == EXTRAS_SOURCE)
    {
        Some(slot) => {
            slot.kept.push(String::new());
            slot.kept.extend(kept.clone());
            slot.report = report;
        }
        None => profile.imports.push(Imported {
            source: EXTRAS_SOURCE.to_string(),
            kept: kept.clone(),
            report,
        }),
    }
    kept
}
