use super::rebuilt;

#[test]
fn only_build_output_and_caches_are_made_again() {
    for path in [
        "target/",
        "web/node_modules/",
        "app/.dart_tool/",
        "py/pkg/__pycache__/",
        ".DS_Store",
        "web/.DS_Store",
    ] {
        assert!(rebuilt(path), "{path}");
    }
    for path in [
        "target",
        "node_modules",
        "target/debug/app",
        "src/target/.env",
        "src/target/keys/",
        "web/node_modules/a/index.js",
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
