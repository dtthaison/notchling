use super::Release;
use std::cmp::Ordering;

struct Parts {
    core: [u64; 3],
    pre: Option<String>,
}

fn parts(version: &str) -> Parts {
    let version = version.trim().trim_start_matches(['v', 'V']);
    let version = version.split('+').next().unwrap_or("");
    let (core, pre) = match version.split_once('-') {
        Some((core, pre)) => (core, Some(pre.to_string())),
        None => (version, None),
    };
    let mut nums = [0u64; 3];
    for (slot, part) in nums.iter_mut().zip(core.split('.')) {
        *slot = part.trim().parse().unwrap_or(0);
    }
    Parts {
        core: nums,
        pre: pre.filter(|p| !p.is_empty()),
    }
}

fn compare_pre(a: &Option<String>, b: &Option<String>) -> Ordering {
    match (a, b) {
        (None, None) => Ordering::Equal,
        (None, Some(_)) => Ordering::Greater,
        (Some(_), None) => Ordering::Less,
        (Some(a), Some(b)) => {
            let mut left = a.split('.');
            let mut right = b.split('.');
            loop {
                match (left.next(), right.next()) {
                    (None, None) => return Ordering::Equal,
                    (None, Some(_)) => return Ordering::Less,
                    (Some(_), None) => return Ordering::Greater,
                    (Some(x), Some(y)) => {
                        let order = match (x.parse::<u64>(), y.parse::<u64>()) {
                            (Ok(x), Ok(y)) => x.cmp(&y),
                            (Ok(_), Err(_)) => Ordering::Less,
                            (Err(_), Ok(_)) => Ordering::Greater,
                            (Err(_), Err(_)) => x.cmp(y),
                        };
                        if order != Ordering::Equal {
                            return order;
                        }
                    }
                }
            }
        }
    }
}

pub fn compare(a: &str, b: &str) -> Ordering {
    let a = parts(a);
    let b = parts(b);
    a.core
        .cmp(&b.core)
        .then_with(|| compare_pre(&a.pre, &b.pre))
}

pub fn is_newer(a: &str, b: &str) -> bool {
    compare(a, b) == Ordering::Greater
}

pub fn due(current: &str, seen: Option<&str>, enabled: bool) -> bool {
    if !enabled {
        return false;
    }
    match seen.map(str::trim) {
        None | Some("") => true,
        Some(seen) => is_newer(current, seen),
    }
}

fn bare(version: &str) -> &str {
    version.trim().trim_start_matches(['v', 'V'])
}

pub fn find<'a>(releases: &'a [Release], version: &str) -> Option<&'a Release> {
    let wanted = bare(version);
    releases.iter().find(|r| bare(&r.version) == wanted)
}

pub fn top<'a>(releases: &'a [Release], current: &str) -> Option<&'a Release> {
    releases
        .iter()
        .find(|r| compare(&r.version, current) == Ordering::Equal)
        .or_else(|| {
            releases
                .iter()
                .filter(|r| !is_newer(&r.version, current))
                .max_by(|a, b| compare(&a.version, &b.version))
        })
        .or_else(|| releases.first())
}
