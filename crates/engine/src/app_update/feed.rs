use super::download::version_key;
use super::sums::valid_version;
use crate::machines::release_download::{ReleaseDownloads, RELEASE_BASE};
use std::path::Path;

pub const MAX_FEED: u64 = 2 * 1024 * 1024;

pub fn feed_url() -> String {
    format!("{RELEASE_BASE}appcast/appcast.xml")
}

fn tag_text<'a>(item: &'a str, tag: &str) -> Option<&'a str> {
    let open = format!("<{tag}>");
    let close = format!("</{tag}>");
    let start = item.find(&open)? + open.len();
    let end = item[start..].find(&close)? + start;
    Some(item[start..end].trim())
}

fn attr_text<'a>(item: &'a str, attr: &str) -> Option<&'a str> {
    let open = format!("{attr}=\"");
    let start = item.find(&open)? + open.len();
    let end = item[start..].find('"')? + start;
    Some(item[start..end].trim())
}

fn item_version(item: &str) -> Option<(String, bool)> {
    let short = tag_text(item, "sparkle:shortVersionString")
        .or_else(|| attr_text(item, "sparkle:shortVersionString"))?;
    let short = short.strip_prefix('v').unwrap_or(short);
    if !valid_version(short) {
        return None;
    }
    let beta_channel = tag_text(item, "sparkle:channel") == Some("beta");
    (beta_channel == short.contains("-beta.")).then(|| (short.to_string(), beta_channel))
}

pub fn newest(feed: &str, current: &str) -> Option<String> {
    let current_beta = current.contains("-beta.");
    let mut best: Option<String> = None;
    for chunk in feed.split("<item>").skip(1) {
        let item = chunk.split("</item>").next().unwrap_or_default();
        let Some((version, beta)) = item_version(item) else {
            continue;
        };
        if beta && !current_beta {
            continue;
        }
        if best
            .as_deref()
            .is_none_or(|b| version_key(&version) > version_key(b))
        {
            best = Some(version);
        }
    }
    best.filter(|b| version_key(b) > version_key(current))
}

pub fn beta_ahead(feed: &str) -> bool {
    let mut stable: Option<String> = None;
    let mut beta: Option<String> = None;
    for chunk in feed.split("<item>").skip(1) {
        let item = chunk.split("</item>").next().unwrap_or_default();
        let Some((version, is_beta)) = item_version(item) else {
            continue;
        };
        let slot = if is_beta { &mut beta } else { &mut stable };
        if slot
            .as_deref()
            .is_none_or(|b| version_key(&version) > version_key(b))
        {
            *slot = Some(version);
        }
    }
    match (beta, stable) {
        (Some(beta), Some(stable)) => version_key(&beta) > version_key(&stable),
        (Some(_), None) => true,
        _ => false,
    }
}

pub fn check(
    downloads: &dyn ReleaseDownloads,
    updates: &Path,
    current: &str,
) -> Result<Option<String>, String> {
    if !valid_version(current) {
        return Err("this build's version isn't a release number".into());
    }
    std::fs::create_dir_all(updates).map_err(|e| e.to_string())?;
    let dest = updates.join(".appcast.xml");
    let fetched = downloads.fetch(&feed_url(), &dest, MAX_FEED);
    let text = match fetched {
        Ok(()) => std::fs::read_to_string(&dest).map_err(|e| e.to_string()),
        Err(why) => Err(why),
    };
    let _ = std::fs::remove_file(&dest);
    Ok(newest(&text?, current))
}
