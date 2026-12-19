use super::download::{
    download, newest_ready, prune, ready, release_team, verified_team, zip_name, DittoUnzip, Unzip,
    MARKER,
};
use super::feed::{self, feed_url, newest};
use super::sums;
use crate::machines::release_download::ReleaseDownloads;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;

static NEXT: AtomicUsize = AtomicUsize::new(0);

const V: &str = "2.10.0";
const APPCAST: &str = include_str!("../../../app/fixtures/welcome/appcast.xml");

fn scratch(name: &str) -> PathBuf {
    let n = NEXT.fetch_add(1, Ordering::SeqCst);
    let pid = std::process::id();
    let leaf = format!("nl-update-{pid}-{name}-{n}");
    let dir = std::env::temp_dir().join(leaf);
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    crate::test_tmp::sweep_at_exit(dir)
}

fn manifest() -> String {
    let sha = "a".repeat(64);
    let file = format!("{{\"sha256\": \"{sha}\", \"size\": 1}}");
    let files = format!("{{\"notchling-linux-x86_64\": {file}}}");
    format!("{{\"build\": \"0123456789ab\", \"files\": {files}}}")
}

fn sums_for(version: &str, zip: &[u8], manifest: &str) -> String {
    let m = sums::sha256_bytes(manifest.as_bytes());
    let z = sums::sha256_bytes(zip);
    let name = zip_name(version);
    let dmg = "b".repeat(64);
    let head = format!("{m}  manifest.json\n{z}  {name}\n");
    format!("{head}{dmg}  Notchling-{version}.dmg\n")
}

struct Release {
    files: BTreeMap<String, Vec<u8>>,
    asked: Mutex<Vec<String>>,
}

impl Release {
    fn new(version: &str, zip: &[u8]) -> Release {
        Release::with_manifest(version, zip, manifest())
    }

    fn with_manifest(version: &str, zip: &[u8], manifest: String) -> Release {
        let sums = sums_for(version, zip, &manifest);
        let mut files = BTreeMap::new();
        files.insert("manifest.json".to_string(), manifest.into_bytes());
        files.insert(zip_name(version), zip.to_vec());
        files.insert("SHA256SUMS".to_string(), sums.into_bytes());
        let asked = Mutex::new(Vec::new());
        Release { files, asked }
    }

    fn put(&mut self, name: &str, bytes: &[u8]) {
        self.files.insert(name.to_string(), bytes.to_vec());
    }

    fn asked(&self) -> Vec<String> {
        self.asked.lock().unwrap().clone()
    }
}

impl ReleaseDownloads for Release {
    fn fetch(&self, url: &str, dest: &Path, max_bytes: u64) -> Result<(), String> {
        self.asked.lock().unwrap().push(url.to_string());
        let name = url.rsplit('/').next().unwrap_or_default();
        let bytes = self.files.get(name).ok_or("404")?;
        if bytes.len() as u64 > max_bytes {
            return Err("too large".into());
        }
        std::fs::write(dest, bytes).map_err(|e| e.to_string())
    }
}

struct FakeUnzip(&'static str);

impl Unzip for FakeUnzip {
    fn unzip(&self, zip: &Path, into: &Path) -> Result<(), String> {
        assert!(zip.is_file());
        let contents = into.join("Notchling.app").join("Contents");
        std::fs::create_dir_all(&contents).unwrap();
        let key = "<key>CFBundleShortVersionString</key>";
        let v = self.0;
        let tag = format!("{key}<string>{v}</string>");
        let plist = format!("<plist><dict>\n{tag}\n</dict></plist>");
        std::fs::write(contents.join("Info.plist"), plist).unwrap();
        Ok(())
    }
}

#[test]
fn a_good_release_is_downloaded_checked_and_unpacked() {
    let root = scratch("good");
    let release = Release::new(V, b"zip bytes");
    let app = download(&release, &FakeUnzip(V), &root, V).unwrap();
    assert_eq!(app, root.join(V).join("Notchling.app"));
    assert!(root.join(V).join(MARKER).is_file());
    assert!(!root.join(V).join(zip_name(V)).exists());
    assert_eq!(ready(&root, V), Some(app.clone()));
    assert_eq!(newest_ready(&root), Some((V.to_string(), app.clone())));
    let asked = release.asked();
    assert!(asked[0].ends_with("/v2.10.0/SHA256SUMS"), "{asked:?}");
    assert!(asked.iter().all(|u| u.starts_with("https://")));
    let again = download(&release, &FakeUnzip(V), &root, V).unwrap();
    assert_eq!(again, app);
    assert_eq!(release.asked().len(), asked.len(), "not fetched again");
}

#[test]
fn a_zip_that_does_not_match_its_sum_is_deleted() {
    let root = scratch("badsum");
    let mut release = Release::new(V, b"zip bytes");
    release.put(&zip_name(V), b"tampered");
    let err = download(&release, &FakeUnzip(V), &root, V).unwrap_err();
    assert!(err.contains("SHA-256"), "{err}");
    assert!(!root.join(V).exists());
    assert_eq!(ready(&root, V), None);
}

fn teamed(team: &str) -> String {
    let plain = manifest();
    let head = plain.strip_suffix('}').unwrap();
    format!("{head}, \"team\": \"{team}\"}}")
}

fn release_plan(root: &Path) -> super::swap::SwapPlan {
    let installed = root.join("Applications").join("Notchling.app");
    let staged = root.join(V).join("Notchling.app");
    let team = release_team(root, V).unwrap();
    super::swap::plan("2.9.0", V, &installed, &staged, None).released_by(team)
}

#[test]
fn a_team_named_by_the_manifest_must_sign_the_staged_app() {
    let root = scratch("teamed");
    let release = Release::with_manifest(V, b"zip bytes", teamed("RELEASE123"));
    download(&release, &FakeUnzip(V), &root, V).unwrap();
    assert_eq!(release_team(&root, V), Ok(Some("RELEASE123".to_string())));
    let plan = release_plan(&root);
    assert!(plan.team_check(Some("RELEASE123")).is_ok());
    assert!(plan.team_check(Some("OTHER12345")).is_err());
    assert!(plan.team_check(None).is_err());
}

#[test]
fn without_a_team_in_the_manifest_any_staged_signature_passes() {
    let root = scratch("unteamed");
    let release = Release::new(V, b"zip bytes");
    download(&release, &FakeUnzip(V), &root, V).unwrap();
    assert_eq!(release_team(&root, V), Ok(None));
    let plan = release_plan(&root);
    assert!(plan.team_check(Some("OTHER12345")).is_ok());
    assert!(plan.team_check(Some("RELEASE123")).is_ok());
    assert!(plan.team_check(None).is_ok());
}

#[test]
fn a_manifest_with_an_odd_team_is_refused() {
    let root = scratch("oddteam");
    let release = Release::with_manifest(V, b"zip bytes", teamed("not a team"));
    let err = download(&release, &FakeUnzip(V), &root, V).unwrap_err();
    assert!(err.contains("manifest"), "{err}");
    assert!(release_team(&root, V).is_err());
}

fn edit_marker(root: &Path, edit: impl FnOnce(&mut serde_json::Value)) {
    let file = root.join(V).join(MARKER);
    let mut marker: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();
    edit(&mut marker);
    std::fs::write(&file, marker.to_string()).unwrap();
}

#[test]
fn a_marker_that_is_missing_or_unreadable_or_odd_is_an_error_not_no_team() {
    let root = scratch("badmarker");
    let release = Release::with_manifest(V, b"zip bytes", teamed("RELEASE123"));
    download(&release, &FakeUnzip(V), &root, V).unwrap();
    edit_marker(&root, |m| m["team"] = "not a team".into());
    assert!(release_team(&root, V).is_err());
    std::fs::write(root.join(V).join(MARKER), b"{not json").unwrap();
    assert!(release_team(&root, V).is_err());
    std::fs::remove_file(root.join(V).join(MARKER)).unwrap();
    assert!(release_team(&root, V).is_err());
    assert!(release_team(&root, "2.11.0").is_err());
}

#[test]
fn the_verified_team_comes_from_the_manifest_the_sums_list() {
    let root = scratch("verified");
    let release = Release::with_manifest(V, b"zip bytes", teamed("RELEASE123"));
    download(&release, &FakeUnzip(V), &root, V).unwrap();
    assert_eq!(verified_team(&root, V), Ok(Some("RELEASE123".to_string())));
    let plain = scratch("verified-plain");
    download(&Release::new(V, b"zip bytes"), &FakeUnzip(V), &plain, V).unwrap();
    assert_eq!(verified_team(&plain, V), Ok(None));
}

#[test]
fn an_edited_marker_team_fails_the_verified_team() {
    let root = scratch("editedteam");
    let release = Release::with_manifest(V, b"zip bytes", teamed("RELEASE123"));
    download(&release, &FakeUnzip(V), &root, V).unwrap();
    edit_marker(&root, |m| {
        m.as_object_mut().unwrap().remove("team");
    });
    assert_eq!(release_team(&root, V), Ok(None));
    assert!(verified_team(&root, V).is_err());
    edit_marker(&root, |m| m["team"] = "OTHER12345".into());
    assert!(verified_team(&root, V).is_err());
}

#[test]
fn an_edited_or_missing_manifest_or_sums_fails_the_verified_team() {
    let root = scratch("editedmanifest");
    let release = Release::with_manifest(V, b"zip bytes", teamed("RELEASE123"));
    download(&release, &FakeUnzip(V), &root, V).unwrap();
    let dir = root.join(V);
    std::fs::write(dir.join("manifest.json"), manifest()).unwrap();
    assert!(verified_team(&root, V).is_err());
    std::fs::remove_file(dir.join("manifest.json")).unwrap();
    assert!(verified_team(&root, V).is_err());
    let other = scratch("editedsums");
    download(&release, &FakeUnzip(V), &other, V).unwrap();
    edit_marker(&other, |m| m["sha256"] = "c".repeat(64).into());
    assert!(verified_team(&other, V).is_err());
    std::fs::remove_file(other.join(V).join("SHA256SUMS")).unwrap();
    assert!(verified_team(&other, V).is_err());
}

#[test]
fn a_manifest_that_does_not_match_or_read_is_refused() {
    let root = scratch("badmanifest");
    let mut release = Release::new(V, b"zip bytes");
    release.put("manifest.json", b"{}");
    let err = download(&release, &FakeUnzip(V), &root, V).unwrap_err();
    assert!(err.contains("manifest.json"), "{err}");
    assert!(!root.join(V).exists());
}

#[test]
fn a_zip_holding_another_version_is_refused() {
    let root = scratch("wrongversion");
    let release = Release::new(V, b"zip bytes");
    let err = download(&release, &FakeUnzip("2.9.0"), &root, V).unwrap_err();
    assert!(err.contains("2.9.0"), "{err}");
    assert!(!root.join(V).exists());
}

#[test]
fn a_missing_zip_line_or_bad_version_fails_before_the_zip() {
    let root = scratch("nozip");
    let mut release = Release::new(V, b"zip bytes");
    let m = sums::sha256_bytes(manifest().as_bytes());
    release.put("SHA256SUMS", format!("{m}  manifest.json\n").as_bytes());
    let err = download(&release, &FakeUnzip(V), &root, V).unwrap_err();
    assert!(err.contains("doesn't list"), "{err}");
    assert!(!release.asked().iter().any(|u| u.ends_with(".zip")));
    for bad in ["", "2.10", "../2.10.0", "2.10.0/x", "v2.10.0"] {
        let tried = download(&release, &FakeUnzip(V), &root, bad);
        assert!(tried.is_err(), "{bad}");
    }
}

#[test]
fn prune_keeps_only_the_named_version() {
    let root = scratch("prune");
    for v in ["2.8.0", "2.9.0", V] {
        std::fs::create_dir_all(root.join(v)).unwrap();
    }
    prune(&root, Some(V));
    assert!(root.join(V).is_dir());
    assert!(!root.join("2.9.0").exists());
    assert!(!root.join("2.8.0").exists());
}

#[test]
fn sums_parse_gnu_lines_and_skip_junk() {
    let a = "a".repeat(64);
    let upper = "Z".repeat(64);
    let good = format!("{a}  Notchling-2.10.0.zip\n{a} *bin.dmg\n");
    let junk = format!("not a line\n{upper}  x\n{a}  dir/file\n");
    let text = format!("{good}{junk}");
    let parsed = sums::parse(&text);
    assert_eq!(parsed.get("Notchling-2.10.0.zip"), Some(&a));
    assert_eq!(parsed.get("bin.dmg"), Some(&a));
    assert_eq!(parsed.len(), 2);
}

#[test]
fn versions_are_plain_release_numbers() {
    for good in ["2.10.0", "0.1.0", "3.0.0-beta.2"] {
        assert!(sums::valid_version(good), "{good}");
    }
    let bad = [
        "",
        "2.10",
        "2.10.0.1",
        "v2.10.0",
        "2.10.0-rc.1",
        "../1.0.0",
        "1.0.0-beta.",
    ];
    for b in bad {
        assert!(!sums::valid_version(b), "{b}");
    }
}

#[test]
fn the_feed_offers_the_newest_release_on_this_build_s_channel() {
    assert_eq!(newest(APPCAST, "1.2.0").as_deref(), Some("1.2.1"));
    assert_eq!(newest(APPCAST, "1.2.1"), None);
    let beta = newest(APPCAST, "1.3.0-beta.1");
    assert_eq!(beta.as_deref(), Some("1.3.0-beta.2"));
    assert_eq!(newest(APPCAST, "1.3.0-beta.2"), None);
    assert_eq!(newest("not xml", "1.0.0"), None);
}

#[test]
fn a_check_fetches_the_feed_and_leaves_no_file() {
    let root = scratch("feed");
    let mut release = Release::new("1.2.1", b"zip");
    release.put("appcast.xml", APPCAST.as_bytes());
    let found = feed::check(&release, &root, "1.2.0").unwrap();
    assert_eq!(found.as_deref(), Some("1.2.1"));
    assert_eq!(release.asked(), vec![feed_url()]);
    assert!(!root.join(".appcast.xml").exists());
    assert!(feed::check(&release, &root, "dev").is_err());
}

#[test]
fn ditto_unpacks_into_the_folder() {
    let zip = Path::new("z").join("Notchling-2.10.0.zip");
    let into = Path::new("z").join(V);
    let argv = DittoUnzip::argv(&zip, &into);
    assert_eq!(argv[..3], ["/usr/bin/ditto", "-x", "-k"]);
    assert_eq!(argv.len(), 5);
}
