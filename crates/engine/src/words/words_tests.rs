#[test]
fn the_engine_build_has_no_locale_dependency() {
    let manifest = include_str!("../../Cargo.toml");
    let mut section = "";
    for line in manifest.lines() {
        let line = line.trim();
        if line.starts_with('[') {
            section = line;
            continue;
        }
        if section == "[dependencies]" || section == "[build-dependencies]" {
            assert!(
                !line.starts_with("notchling-locale"),
                "the engine must not depend on notchling-locale: {line}"
            );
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
