#[test]
fn the_engine_build_has_no_locale_dependency() {
    for manifest in [
        include_str!("../../Cargo.toml"),
        include_str!("../../../transcript/Cargo.toml"),
        include_str!("../../../engine/Cargo.toml"),
    ] {
        let mut section = "";
        for line in manifest.lines() {
            let line = line.trim();
            if line.starts_with('[') {
                section = line;
                continue;
            }
            if section == "[dependencies]" && line.starts_with("notchling-locale") {
                assert!(
                    line.contains("optional = true"),
                    "the engine may depend on notchling-locale only optionally, for test-words: {line}"
                );
            }
            if section == "[build-dependencies]" {
                assert!(
                    !line.starts_with("notchling-locale"),
                    "the engine must not build with notchling-locale: {line}"
                );
            }
            if section == "[features]" && line.contains("notchling-locale") {
                assert!(
                    line.starts_with("test-words ="),
                    "only test-words may turn notchling-locale on: {line}"
                );
            }
            if section == "[features]" && line.starts_with("default") {
                assert!(
                    !line.contains("test-words"),
                    "test-words is for tests only: {line}"
                );
            }
        }
    }
}

#[test]
fn words_resolve_through_the_test_resolver() {
    assert!(super::installed());
    assert_eq!(
        super::delegate::needs_checks(),
        notchling_locale::delegate::needs_checks()
    );
}
