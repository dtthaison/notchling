#[cfg(not(unix))]
use super::features::save;
use super::features::{
    host_of, is_test_host, load, load_from, parse, FeaturesFile, FEATURES_PATH, MAX_BYTES,
    MAX_FEATURES,
};
use super::files::{probe_under, MemFiles, Probe};
use super::model::ItemState;
use super::{scan, NoSpawn};
use serde_json::{json, Value};

type SetField = fn(&mut Value, String);

fn good() -> Value {
    json!({
        "version": 1,
        "targets": [{"id": "dev", "kind": "test", "url": "http://localhost:3000"}],
        "features": [
            {
                "id": "replies",
                "title": "Replying to sessions",
                "surfaces": ["mac-app", "cli"],
                "entryPoints": ["notchling session send"],
                "journeys": [
                    {"id": "reply", "title": "Reply to a waiting session", "steps": ["Open Chat", "Send"]}
                ],
                "driver": "xcuitest",
                "target": "dev"
            },
            {
                "id": "inbox",
                "title": "Inbox",
                "journeys": [{"id": "main", "title": "Open the Inbox"}]
            }
        ]
    })
}

fn refused(value: Value) -> String {
    match parse(value.to_string().as_bytes()) {
        Ok(_) => panic!("accepted {value}"),
        Err(e) => e,
    }
}

#[test]
fn a_full_file_parses_and_writes_back_the_same() {
    let file = parse(good().to_string().as_bytes()).expect("parses");
    assert_eq!(file.features.len(), 2);
    assert_eq!(file.journey_count(), 2);
    assert_eq!(file.features[0].driver.as_deref(), Some("xcuitest"));
    assert_eq!(file.features[0].target.as_deref(), Some("dev"));
    assert!(file.features[1].surfaces.is_empty());
    let again = parse(&file.to_bytes()).expect("round trip");
    assert_eq!(again, file);
}

#[test]
fn an_empty_feature_list_is_refused() {
    let message = match parse(br#"{"version": 1, "features": []}"#) {
        Ok(_) => panic!("accepted an empty list"),
        Err(e) => e,
    };
    assert!(message.contains("at least one feature"), "{message}");
    assert!(parse(&FeaturesFile::default().to_bytes()).is_err());
}

#[test]
fn target_hosts_must_be_test_hosts() {
    for url in [
        "http://localhost:3000",
        "http://127.0.0.1:8080/x",
        "http://[::1]:5173",
        "https://shop.localhost",
        "https://shop.test/path",
        "https://staging.example.com",
        "https://dev.example.com",
        "https://test.example.com",
        "https://qa.example.com",
        "https://sandbox.example.com",
        "https://preview.example.com:8443",
        "https://user:pw@staging.example.com/",
        "http://LOCALHOST",
        "https://stage.example.com",
        "https://dev.shop.example.co.uk",
    ] {
        let mut ok = good();
        ok["targets"][0]["url"] = json!(url);
        assert!(parse(ok.to_string().as_bytes()).is_ok(), "{url}");
    }
    for url in [
        "https://example.com",
        "https://www.example.com",
        "https://shop-staging.example.com",
        "https://example.com.staging.evil.io",
        "https://localhost.example.com",
        "https://staging.example.com@evil.example.com",
        "https://10.0.0.5",
        "https://[2001:db8::1]",
        "https://",
        "https://dev.com",
        "https://staging.io",
        "https://dev",
        "https://development.example.com",
        "https://dev..com",
        "https://local",
        "http://printer.local",
        "https://dev.example.c",
        "https://staging.exa_mple.com",
        "https://staging.ex\u{e4}mple.com",
        "https://staging.example.com%2e",
        "https://shop.local",
    ] {
        let mut bad = good();
        bad["targets"][0]["url"] = json!(url);
        let message = refused(bad);
        assert!(
            message.contains("not a test host") || message.contains("no host"),
            "{url}: {message}"
        );
    }
    assert_eq!(host_of("https://a.test:1/x?y#z").as_deref(), Some("a.test"));
    assert_eq!(host_of("http://[::1]:80").as_deref(), Some("[::1]"));
    assert!(is_test_host("app.localhost"));
    assert!(!is_test_host("example.com"));
    assert!(is_test_host("dev.example.com"));
    assert!(!is_test_host("dev.com"));
    let mut two = good();
    two["targets"][0]["url"] = json!("https://dev.com");
    assert!(refused(two).contains("at least three labels"));
}

fn scratch(tag: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "notchling-features-{tag}-{}-{}",
        std::process::id(),
        super::write_under::temp_name("x")
    ));
    std::fs::create_dir_all(&dir).ok();
    dir
}

#[test]
fn a_file_where_the_folder_should_be_is_found_and_unreadable() {
    let root = scratch("under-file");
    std::fs::write(root.join(".notchling"), "mine").ok();
    let loaded = load(&root);
    assert!(loaded.found && loaded.blocked() && !loaded.link);
    assert!(loaded
        .error
        .as_deref()
        .is_some_and(|e| e.contains("not a folder")));
    assert_eq!(probe_under(&root, FEATURES_PATH, 1024), Probe::Missing);
    assert_eq!(
        std::fs::read_to_string(root.join(".notchling"))
            .ok()
            .as_deref(),
        Some("mine")
    );
    std::fs::remove_dir_all(&root).ok();
}

#[cfg(not(unix))]
#[test]
fn writing_is_refused_where_links_cannot_be_refused_on_the_way() {
    let root = scratch("unsupported");
    assert_eq!(
        save(&root, b"{}"),
        Err(super::write_under::WriteFail::Unsupported)
    );
    assert!(!root.join(".notchling").exists());
    std::fs::remove_dir_all(&root).ok();
}

#[test]
fn hidden_characters_are_refused_in_every_text_field() {
    let hidden = [
        '\u{200B}',
        '\u{200D}',
        '\u{202E}',
        '\u{2066}',
        '\u{FEFF}',
        '\u{00A0}',
        '\u{3000}',
        '\u{00AD}',
        '\u{E0041}',
    ];
    let fields: [(&str, SetField); 6] = [
        ("features[0].title", |v, s| {
            v["features"][0]["title"] = json!(s)
        }),
        ("features[0].journeys[0].title", |v, s| {
            v["features"][0]["journeys"][0]["title"] = json!(s)
        }),
        ("features[0].journeys[0].steps[0]", |v, s| {
            v["features"][0]["journeys"][0]["steps"][0] = json!(s)
        }),
        ("features[0].entryPoints[0]", |v, s| {
            v["features"][0]["entryPoints"][0] = json!(s)
        }),
        ("targets[0].note", |v, s| v["targets"][0]["note"] = json!(s)),
        ("targets[0].url", |v, s| v["targets"][0]["url"] = json!(s)),
    ];
    for c in hidden {
        for (at, set) in &fields {
            let mut bad = good();
            let text = if at.ends_with("url") {
                format!("http://localhost:3000/a{c}b")
            } else {
                format!("Open{c}the shop")
            };
            set(&mut bad, text);
            let message = refused(bad);
            assert!(
                message.contains(at) && message.contains("invisible"),
                "{at} {:04X}: {message}",
                c as u32
            );
        }
    }
    let mut plain = good();
    plain["features"][0]["title"] = json!("Café and Ünïcode – fine");
    assert!(parse(plain.to_string().as_bytes()).is_ok());
}

#[test]
fn a_url_with_a_backslash_is_refused() {
    for url in [
        "https://evil.example.com\\@staging.example.com",
        "https://staging.example.com\\evil",
        "http://localhost\\..\\x",
        "https://evil.example.com\\.test",
    ] {
        let mut bad = good();
        bad["targets"][0]["url"] = json!(url);
        assert!(refused(bad).contains("backslash"), "{url}");
    }
    assert_eq!(
        host_of("https://evil.example.com\\@staging.example.com").as_deref(),
        Some("evil.example.com")
    );
}

#[test]
fn unknown_keys_are_refused_at_every_level() {
    let mut top = good();
    top["extra"] = json!(1);
    assert!(refused(top).contains("extra"));
    let mut feature = good();
    feature["features"][0]["notes"] = json!("x");
    assert!(refused(feature).contains("features[0].notes"));
    let mut journey = good();
    journey["features"][0]["journeys"][0]["when"] = json!("x");
    assert!(refused(journey).contains("features[0].journeys[0].when"));
    let mut target = good();
    target["targets"][0]["password"] = json!("x");
    assert!(refused(target).contains("targets[0].password"));
}

#[test]
fn the_version_must_be_one() {
    let mut v = good();
    v["version"] = json!(2);
    assert!(refused(v).contains("version 2"));
    let mut missing = good();
    if let Some(map) = missing.as_object_mut() {
        map.remove("version");
    }
    assert!(refused(missing).contains("version is missing"));
}

#[test]
fn a_feature_needs_an_id_a_title_and_a_journey() {
    let mut bad_id = good();
    bad_id["features"][0]["id"] = json!("Has Spaces");
    assert!(refused(bad_id).contains("features[0].id"));
    let mut no_title = good();
    no_title["features"][0]["title"] = json!("  ");
    assert!(refused(no_title).contains("features[0].title"));
    let mut no_journeys = good();
    no_journeys["features"][0]["journeys"] = json!([]);
    assert!(refused(no_journeys).contains("at least one journey"));
    let mut twice = good();
    twice["features"][1]["id"] = json!("replies");
    assert!(refused(twice).contains("used twice"));
    let mut journey_twice = good();
    journey_twice["features"][0]["journeys"] = json!([
        {"id": "a", "title": "A"}, {"id": "a", "title": "B"}
    ]);
    assert!(refused(journey_twice).contains("used twice"));
}

#[test]
fn only_test_targets_are_accepted() {
    let mut prod = good();
    prod["targets"][0]["kind"] = json!("production");
    assert!(refused(prod).contains("test targets"));
    let mut url = good();
    url["targets"][0]["url"] = json!("ftp://example.com");
    assert!(refused(url).contains("http"));
    let mut unknown = good();
    unknown["features"][0]["target"] = json!("staging");
    assert!(refused(unknown).contains("not one of the targets"));
}

#[test]
fn sizes_are_bounded() {
    let mut long = good();
    long["features"][0]["title"] = json!("x".repeat(201));
    assert!(refused(long).contains("200"));
    let mut control = good();
    control["features"][0]["title"] = json!("a\u{7}b");
    assert!(refused(control).contains("control"));
    let many: Vec<Value> = (0..=MAX_FEATURES)
        .map(|i| json!({"id": format!("f{i}"), "title": "F", "journeys": [{"id": "m", "title": "M"}]}))
        .collect();
    let file = json!({"version": 1, "features": many});
    let text = file.to_string();
    let message = match parse(text.as_bytes()) {
        Ok(_) => panic!("accepted too many"),
        Err(e) => e,
    };
    assert!(
        message.contains("more than") || message.contains("KiB"),
        "{message}"
    );
    let big = vec![b' '; MAX_BYTES + 1];
    assert!(parse(&big).is_err_and(|e| e.contains("KiB")));
    let mut surfaces = good();
    surfaces["features"][0]["surfaces"] = json!(["a", "a"]);
    assert!(refused(surfaces).contains("twice"));
}

#[test]
fn not_json_and_not_utf8_are_refused() {
    assert!(parse(b"{").is_err_and(|e| e.contains("not JSON")));
    assert!(parse(&[0xff, 0xfe]).is_err_and(|e| e.contains("UTF-8")));
    assert!(parse(b"[]").is_err_and(|e| e.contains("object")));
}

#[test]
fn loading_reports_found_hash_and_error() {
    let none = load_from(Probe::Missing);
    assert!(!none.found && !none.valid() && none.error.is_none());
    let ok = load_from(Probe::File(good().to_string().into_bytes()));
    assert!(ok.found && ok.valid());
    assert_eq!(ok.sha256.as_deref().map(str::len), Some(64));
    let bad = load_from(Probe::File(b"{}".to_vec()));
    assert!(bad.found && !bad.valid());
    assert!(bad.sha256.is_some());
    assert!(bad.error.is_some_and(|e| e.contains("version")));
    let link = load_from(Probe::Refused("is a link".to_string()));
    assert!(link.error.is_some_and(|e| e.contains(FEATURES_PATH)));
}

fn walkthroughs(files: &MemFiles) -> ItemState {
    let card = scan("p", files, &NoSpawn);
    let layer = card
        .layers
        .iter()
        .find(|l| l.items.iter().any(|i| i.item == "walkthroughs"))
        .expect("walkthroughs item");
    assert_eq!(layer.id.id(), "L3-tests");
    layer
        .items
        .iter()
        .find(|i| i.item == "walkthroughs")
        .map(|i| i.state)
        .expect("item")
}

#[test]
fn the_walkthroughs_item_is_met_only_by_a_valid_file() {
    let text = good().to_string();
    let valid = MemFiles::new(&[("Cargo.toml", "[package]"), (FEATURES_PATH, text.as_str())]);
    assert_eq!(walkthroughs(&valid), ItemState::Present);
    let broken = MemFiles::new(&[
        ("Cargo.toml", "[package]"),
        (FEATURES_PATH, "{\"version\": 9}"),
    ]);
    assert_eq!(walkthroughs(&broken), ItemState::Partial);
    let none = MemFiles::new(&[("Cargo.toml", "[package]")]);
    assert_eq!(walkthroughs(&none), ItemState::Missing);
    let nested = MemFiles::new(&[
        ("Cargo.toml", "[package]"),
        ("sub/.notchling/features.json", text.as_str()),
    ]);
    assert_eq!(walkthroughs(&nested), ItemState::Missing);
}
