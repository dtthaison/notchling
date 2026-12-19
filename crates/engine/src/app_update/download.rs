use super::{sums, unpack};
use crate::machines::dist_manifest;
use crate::machines::release_download::{release_url, ReleaseDownloads};
use crate::machines::runner::{Call, Runner};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::Arc;

pub const MAX_SMALL: u64 = 64 * 1024;
pub const MAX_ZIP: u64 = 512 * 1024 * 1024;
pub const APP_NAME: &str = "Notchling.app";
pub const MARKER: &str = "ready.json";
const UNZIP_SECS: u64 = 300;
const UNPACKED: &str = "unpacked";

pub fn zip_name(version: &str) -> String {
    format!("Notchling-{version}.zip")
}

pub fn updates_dir(data_root: &Path) -> PathBuf {
    data_root.join("updates")
}

pub trait Unzip: Send + Sync {
    fn unzip(&self, zip: &Path, into: &Path) -> Result<(), String>;
    fn names(&self, _zip: &Path) -> Result<String, String> {
        Ok(String::new())
    }
}

pub struct DittoUnzip {
    runner: Arc<dyn Runner>,
}

impl DittoUnzip {
    pub fn new(runner: Arc<dyn Runner>) -> DittoUnzip {
        DittoUnzip { runner }
    }

    pub fn argv(zip: &Path, into: &Path) -> Vec<String> {
        vec![
            "/usr/bin/ditto".to_string(),
            "-x".to_string(),
            "-k".to_string(),
            zip.to_string_lossy().into_owned(),
            into.to_string_lossy().into_owned(),
        ]
    }
}

impl Unzip for DittoUnzip {
    fn unzip(&self, zip: &Path, into: &Path) -> Result<(), String> {
        let done = self
            .runner
            .run(&Call::secs(Self::argv(zip, into), UNZIP_SECS));
        match done.code {
            0 => Ok(()),
            code => Err(format!(
                "the update couldn't be unpacked (ditto exit {code})"
            )),
        }
    }

    fn names(&self, zip: &Path) -> Result<String, String> {
        let done = self
            .runner
            .run(&Call::secs(unpack::names_argv(zip), UNZIP_SECS));
        match done.code {
            0 => Ok(done.out),
            code => Err(format!(
                "the update couldn't be listed (zipinfo exit {code})"
            )),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Marker {
    pub version: String,
    pub sha256: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub team: Option<String>,
}

fn read_small(file: &Path) -> Result<Vec<u8>, String> {
    let name = file.file_name().unwrap_or_default().to_string_lossy();
    let len = std::fs::metadata(file)
        .map_err(|_| format!("the update's {name} is missing"))?
        .len();
    if len > MAX_SMALL {
        return Err(format!("the update's {name} is too large"));
    }
    std::fs::read(file).map_err(|_| format!("the update's {name} can't be read"))
}

fn marker_of(updates: &Path, version: &str) -> Result<Marker, String> {
    ready(updates, version).ok_or("the update isn't downloaded")?;
    let bytes = read_small(&updates.join(version).join(MARKER))?;
    serde_json::from_slice(&bytes).map_err(|_| format!("the update's {MARKER} can't be read"))
}

pub fn release_team(updates: &Path, version: &str) -> Result<Option<String>, String> {
    match marker_of(updates, version)?.team {
        None => Ok(None),
        Some(team) if dist_manifest::plain_team(&team) => Ok(Some(team)),
        Some(_) => Err(format!("the update's {MARKER} names an odd team")),
    }
}

pub fn verified_team(updates: &Path, version: &str) -> Result<Option<String>, String> {
    let marked = release_team(updates, version)?;
    let marker = marker_of(updates, version)?;
    let dir = updates.join(version);
    let sums_bytes = read_small(&dir.join("SHA256SUMS"))?;
    let listed = sums::parse(&String::from_utf8_lossy(&sums_bytes));
    let manifest = read_small(&dir.join("manifest.json"))?;
    if listed.get("manifest.json") != Some(&sums::sha256_bytes(&manifest)) {
        return Err("manifest.json doesn't match SHA256SUMS".into());
    }
    if listed.get(&zip_name(version)) != Some(&marker.sha256) {
        return Err(format!("the update's {MARKER} doesn't match SHA256SUMS"));
    }
    let team = dist_manifest::parse(&manifest)
        .ok_or("the release manifest isn't readable")?
        .team;
    if team != marked {
        return Err(format!(
            "the update's {MARKER} doesn't match the release manifest"
        ));
    }
    Ok(team)
}

pub fn ready(updates: &Path, version: &str) -> Option<PathBuf> {
    if !sums::valid_version(version) {
        return None;
    }
    let dir = updates.join(version);
    let bytes = std::fs::read(dir.join(MARKER)).ok()?;
    let marker: Marker = serde_json::from_slice(&bytes).ok()?;
    let app = dir.join(APP_NAME);
    let same = marker.version == version && app_version(&app).as_deref() == Some(version);
    same.then_some(app)
}

pub fn newest_ready(updates: &Path) -> Option<(String, PathBuf)> {
    let entries = std::fs::read_dir(updates).ok()?;
    let mut found: Vec<(String, PathBuf)> = entries
        .filter_map(Result::ok)
        .filter_map(|e| e.file_name().to_str().map(str::to_string))
        .filter_map(|v| ready(updates, &v).map(|p| (v, p)))
        .collect();
    found.sort_by_key(|f| version_key(&f.0));
    found.pop()
}

pub fn version_key(version: &str) -> (u64, u64, u64, u64) {
    let (core, beta) = match version.split_once("-beta.") {
        Some((core, n)) => (core, n.parse::<u64>().unwrap_or(0)),
        None => (version, u64::MAX),
    };
    let mut parts = core.split('.').map(|p| p.parse::<u64>().unwrap_or(0));
    let mut next = || parts.next().unwrap_or(0);
    (next(), next(), next(), beta)
}

pub fn app_version(app: &Path) -> Option<String> {
    let path = app.join("Contents").join("Info.plist");
    let plist = std::fs::read_to_string(path).ok()?;
    sums::plist_string(&plist, "CFBundleShortVersionString")
}

pub fn prune(updates: &Path, keep: Option<&str>) {
    let Ok(entries) = std::fs::read_dir(updates) else {
        return;
    };
    for entry in entries.filter_map(Result::ok) {
        let name = entry.file_name();
        if keep.is_some_and(|k| name.to_str() == Some(k)) {
            continue;
        }
        let _ = std::fs::remove_dir_all(entry.path());
    }
}

fn fetch_small(
    downloads: &dyn ReleaseDownloads,
    version: &str,
    file: &str,
    dir: &Path,
) -> Result<Vec<u8>, String> {
    let dest = dir.join(file);
    downloads.fetch(&release_url(version, file), &dest, MAX_SMALL)?;
    let len = std::fs::metadata(&dest).map_err(|e| e.to_string())?.len();
    if len > MAX_SMALL {
        return Err(format!("{file} is too large"));
    }
    std::fs::read(&dest).map_err(|e| e.to_string())
}

fn fetch_and_check(
    downloads: &dyn ReleaseDownloads,
    unzip: &dyn Unzip,
    version: &str,
    dir: &Path,
) -> Result<PathBuf, String> {
    let sums_bytes = fetch_small(downloads, version, "SHA256SUMS", dir)?;
    let listed = sums::parse(&String::from_utf8_lossy(&sums_bytes));
    let manifest = fetch_small(downloads, version, "manifest.json", dir)?;
    let digest = sums::sha256_bytes(&manifest);
    if listed.get("manifest.json") != Some(&digest) {
        return Err("manifest.json doesn't match SHA256SUMS".into());
    }
    let team = dist_manifest::parse(&manifest)
        .ok_or("the release manifest isn't readable")?
        .team;
    let zip = zip_name(version);
    let want = listed
        .get(&zip)
        .ok_or_else(|| format!("SHA256SUMS doesn't list {zip}"))?
        .clone();
    let zip_path = dir.join(&zip);
    downloads.fetch(&release_url(version, &zip), &zip_path, MAX_ZIP)?;
    if sums::sha256_file(&zip_path).as_deref() != Some(want.as_str()) {
        return Err(format!("{zip} doesn't match its SHA-256"));
    }
    unpack::entries_ok(&unzip.names(&zip_path)?)?;
    let unpacked = dir.join(UNPACKED);
    std::fs::create_dir(&unpacked).map_err(|e| e.to_string())?;
    unzip.unzip(&zip_path, &unpacked)?;
    let _ = std::fs::remove_file(&zip_path);
    unpack::inspect(&unpacked, APP_NAME, unpack::MAX_UNPACKED)?;
    let app = dir.join(APP_NAME);
    std::fs::rename(unpacked.join(APP_NAME), &app).map_err(|e| e.to_string())?;
    let _ = std::fs::remove_dir_all(&unpacked);
    match app_version(&app) {
        Some(found) if found == version => {}
        Some(found) => return Err(format!("the download is Notchling {found}, not {version}")),
        None => return Err("the download holds no Notchling.app".into()),
    }
    let marker = Marker {
        version: version.to_string(),
        sha256: want,
        team,
    };
    let bytes = serde_json::to_vec(&marker).map_err(|e| e.to_string())?;
    std::fs::write(dir.join(MARKER), bytes).map_err(|e| e.to_string())?;
    Ok(app)
}

pub fn download(
    downloads: &dyn ReleaseDownloads,
    unzip: &dyn Unzip,
    updates: &Path,
    version: &str,
) -> Result<PathBuf, String> {
    if !sums::valid_version(version) {
        return Err("that isn't a release version".into());
    }
    if let Some(app) = ready(updates, version) {
        return Ok(app);
    }
    let dir = updates.join(version);
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    match fetch_and_check(downloads, unzip, version, &dir) {
        Ok(app) => {
            prune(updates, Some(version));
            Ok(app)
        }
        Err(why) => {
            let _ = std::fs::remove_dir_all(&dir);
            Err(why)
        }
    }
}
