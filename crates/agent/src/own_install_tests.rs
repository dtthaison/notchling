use super::*;

#[test]
fn only_an_install_of_the_projects_dependencies_names_a_manifest() {
    let folder = Path::new("/work/shop");
    let at = |command: &str| manifest(command, Some(folder));
    for command in [
        "bun install",
        "npm ci",
        "yarn --frozen-lockfile",
        "bun install | tail -n 20",
        "bun install && npm install",
    ] {
        assert_eq!(at(command), Some(folder.join("package.json")), "{command}");
    }
    assert_eq!(
        at("cd api && timeout 90 pnpm install"),
        Some(folder.join("api/package.json"))
    );
    for command in [
        "cd api",
        "cd api | npm install",
        "npm install || true",
        "npm install & ls",
        "npm install | sh",
        "npm install | tail -5 && git push",
        "npm install | tail notes.txt",
        "cd api && npm install && cd .. && npm install",
        "npm i left-pad",
        "npm run install",
        "yarn test",
        "bun --cwd=api install",
        "/tmp/npm install",
    ] {
        assert_eq!(at(command), None, "{command}");
    }
}

#[test]
fn a_manifest_is_self_contained_without_install_scripts_and_local_sources() {
    assert!(self_contained(
        r#"{"scripts":{"test":"x"},"dependencies":{"a":"~1.0.0","b":"npm:c@2"}}"#
    ));
    for text in [
        "[]",
        r#"{"scripts":"x"}"#,
        r#"{"scripts":{"dependencies":"node x.js"}}"#,
        r#"{"overrides":{"a":{"b":"file:./b"}}}"#,
        r#"{"resolutions":{"a":"portal:../a"}}"#,
        r#"{"dependencies":{"a":"."}}"#,
    ] {
        assert!(!self_contained(text), "{text}");
    }
}
