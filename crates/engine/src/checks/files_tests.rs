use super::rebuilt;

#[test]
fn only_build_output_and_caches_are_made_again() {
    for path in [
        "target/",
        "target/debug/app",
        "web/node_modules/",
        "web/node_modules/a/index.js",
        "app/.dart_tool/one.json",
        "py/pkg/__pycache__/",
        ".DS_Store",
        "web/.DS_Store",
    ] {
        assert!(rebuilt(path), "{path}");
    }
    for path in [
        "target",
        "node_modules",
        ".env",
        ".secrets/",
        ".venv/",
        "dist/",
        "build/notes.md",
        "vendor/",
        "my-target/notes.md",
        "notes.DS_Store",
    ] {
        assert!(!rebuilt(path), "{path}");
    }
}
