use super::*;
use std::path::PathBuf;

fn golden(name: &str, value: &Value) {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/golden/github")
        .join(format!("manifest-{name}.json"));
    let text = format!("{}\n", serde_json::to_string_pretty(value).unwrap());
    if std::env::var_os("NOTCHLING_UPDATE_GOLDEN").is_some() {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, &text).unwrap();
        return;
    }
    let want = std::fs::read_to_string(&path).unwrap_or_else(|_| {
        panic!(
            "{} is missing: run the tests with NOTCHLING_UPDATE_GOLDEN=1 and commit it",
            path.display()
        )
    });
    assert_eq!(
        serde_json::from_str::<Value>(&want).unwrap(),
        *value,
        "{} is out of date: run the tests with NOTCHLING_UPDATE_GOLDEN=1",
        path.display()
    );
}

fn input(features: &[Feature]) -> Value {
    manifest(&ManifestInput {
        name: "personal-notchling",
        url: "https://github.com/dtthaison/notchling",
        redirect_url: "http://127.0.0.1:49152/github/app/done",
        features,
    })
    .unwrap()
}

fn sets() -> Vec<(&'static str, Vec<Feature>)> {
    vec![
        ("core", vec![]),
        ("starting", STARTING.to_vec()),
        ("verifier", vec![Feature::Verifier]),
        ("work-status", vec![Feature::WorkStatus]),
        ("reviewer", vec![Feature::Reviewer]),
        ("merge-cards", vec![Feature::MergeCards]),
        ("builder", vec![Feature::Builder]),
        ("all", ALL.to_vec()),
    ]
}

#[test]
fn manifests_match_their_golden_files() {
    for (name, features) in sets() {
        golden(name, &input(&features));
    }
}

#[test]
fn every_feature_set_is_private_without_a_webhook_or_events() {
    let n = ALL.len();
    for mask in 0..(1u32 << n) {
        let features: Vec<Feature> = (0..n)
            .filter(|i| mask & (1 << i) != 0)
            .map(|i| ALL[i])
            .collect();
        let m = input(&features);
        assert_eq!(m["hook_attributes"]["active"], json!(false));
        assert_eq!(m["public"], json!(false));
        assert_eq!(m["default_events"], json!([]));
        assert_eq!(m["default_permissions"]["metadata"], json!("read"));
        checked(&m).unwrap();
        for name in FORBIDDEN {
            let access = m["default_permissions"][name].as_str();
            assert!(
                access.is_none() || (name == "actions" && access == Some("read")),
                "{name} in {features:?}"
            );
        }
    }
}

#[test]
fn an_edited_manifest_with_a_forbidden_permission_is_refused() {
    for (name, access) in [
        ("administration", "read"),
        ("workflows", "write"),
        ("secrets", "read"),
        ("actions", "write"),
        ("members", "read"),
        ("organization_administration", "write"),
    ] {
        let mut m = input(&STARTING);
        m["default_permissions"][name] = json!(access);
        assert!(checked(&m).is_err(), "{name}");
    }
    let mut m = input(&STARTING);
    m["hook_attributes"]["active"] = json!(true);
    assert!(checked(&m).is_err());
}

#[test]
fn the_redirect_must_be_loopback() {
    let out = manifest(&ManifestInput {
        name: "x",
        url: "https://example.com",
        redirect_url: "http://example.com/github/app/done",
        features: &[],
    });
    assert!(out.is_err());
    let out = manifest(&ManifestInput {
        name: "x",
        url: "https://example.com",
        redirect_url: "http://0.0.0.0:1/github/app/done",
        features: &[],
    });
    assert!(out.is_err());
}

#[test]
fn granted_issues_read_misses_issues_write_for_the_verifier() {
    let granted = granted(&json!({"metadata": "read", "issues": "read", "contents": "read"}));
    let out = missing(&granted, &[Feature::Verifier]);
    assert_eq!(
        out,
        vec![Missing {
            feature: Feature::Verifier,
            permission: ISSUES,
            access: Access::Write,
        }]
    );
    assert_eq!(out[0].key(), "issues:write");
    assert!(can_read(&granted, Feature::Verifier));
    assert!(!can_write(&granted, Feature::Verifier));
}

#[test]
fn a_missing_read_stops_the_feature() {
    let granted = granted(&json!({"metadata": "read"}));
    assert!(!can_read(&granted, Feature::Reviewer));
    let full = super::granted(&json!({
        "metadata": "read", "pull_requests": "write", "contents": "read"
    }));
    assert!(can_read(&full, Feature::Reviewer));
    assert!(can_write(&full, Feature::Reviewer));
    assert!(missing(&full, &[Feature::Reviewer]).is_empty());
}

#[test]
fn features_parse_by_id() {
    assert_eq!(
        parse_features("verifier, reviewer,verifier").unwrap(),
        vec![Feature::Verifier, Feature::Reviewer]
    );
    assert!(parse_features("admin").is_err());
    for f in ALL {
        assert_eq!(Feature::parse(f.id()), Some(f));
    }
}

#[test]
fn extra_grants_name_only_the_forbidden_permissions() {
    let perms = serde_json::json!({
        "metadata": "read",
        "issues": "write",
        "administration": "read",
        "actions": "read",
        "workflows": "write",
        "secrets": "read",
    });
    assert_eq!(
        extra_grants(&perms),
        vec!["administration", "secrets", "workflows"]
    );
    let actions = serde_json::json!({"actions": "write"});
    assert_eq!(extra_grants(&actions), vec!["actions"]);
    assert!(extra_grants(&serde_json::json!({})).is_empty());
    assert!(extra_grants(&Value::Null).is_empty());
}
