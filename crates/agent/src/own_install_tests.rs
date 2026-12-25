use super::*;

#[test]
fn only_an_install_of_the_projects_dependencies_names_a_manifest() {
    let folder = Path::new("work/shop");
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
        "./tools/npm install",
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

#[test]
fn only_versions_ranges_tags_and_aliases_are_known_dependencies() {
    let one = |spec: &str| self_contained(&format!(r#"{{"dependencies":{{"a":"{spec}"}}}}"#));
    for spec in [
        "1.2.3",
        "v1.2.3",
        "^4.19.2",
        "~3.23.0",
        ">=1.2.3 <2 || ^3.0.0-beta.1",
        ">= 0.10.0",
        "1.0.0 - 2.0.0",
        "1.x",
        "*",
        "",
        "latest",
        "npm:@scope/name@^1",
        "npm:name",
    ] {
        assert!(one(spec), "{spec}");
    }
    for spec in [
        "git+https://git.example/a.git",
        "git://git.example/a",
        "github:user/repo",
        "https://pkgs.example/a.tgz",
        "user/repo",
        "vendor/pkgs/helper",
        "helper.tgz",
        "helper.tar.gz",
        "1.0.0-x.tar",
        "workspace:*",
        "link:../x",
        "patch:a@1",
        "file:x",
        "~/x",
        "./x",
        "npm:file:x",
        "npm:a@./x",
        "catalog:",
    ] {
        assert!(!one(spec), "{spec}");
    }
}

#[test]
fn a_key_a_package_manager_may_act_on_is_not_ordinary() {
    for text in [
        r#"{"pnpm":{}}"#,
        r#"{"patchedDependencies":{}}"#,
        r#"{"trustedDependencies":["a"]}"#,
        r#"{"onlyBuiltDependencies":["a"]}"#,
        r#"{"allowScripts":{"a":true}}"#,
        r#"{"dependenciesMeta":{}}"#,
        r#"{"devEngines":{}}"#,
        r#"{"gypfile":true}"#,
        r#"{"catalog":{}}"#,
        r#"{"packageManager":"pnpm@https://pkgs.example/pnpm.tgz"}"#,
        r#"{"packageManager":"./tools/pnpm"}"#,
        r#"{"dependencies":["a"]}"#,
        r#"{"dependencies":{"a":{"b":"1.0.0"}}}"#,
    ] {
        assert!(!self_contained(text), "{text}");
    }
    assert!(self_contained(
        r#"{"name":"a","version":"1.0.0","type":"module","bin":{"a":"./a.js"},"engines":{"node":">=20"},"license":"MIT","packageManager":"pnpm@9.1.0+sha512.0af3","overrides":{"a":{".":"2.0.0","b":"^1"}}}"#
    ));
}

#[test]
fn a_yarn_berry_lockfile_of_the_registry_is_registry_only() {
    let lock = "__metadata:\n  version: 8\n  cacheKey: 10c0\n\n\"api@workspace:.\":\n  version: 0.0.0-use.local\n  resolution: \"api@workspace:.\"\n  dependencies:\n    express: \"npm:^4.19.2\"\n  languageName: unknown\n  linkType: soft\n\n\"express@npm:^4.19.2\":\n  version: 4.19.2\n  resolution: \"express@npm:4.19.2\"\n  bin:\n    x: ./cli.js\n  checksum: 10c0/abc\n  languageName: node\n  linkType: hard\n";
    assert!(registry_only("yarn.lock", lock));
    let elsewhere = lock.replace("express@npm:4.19.2", "express@vendor/express");
    assert!(!registry_only("yarn.lock", &elsewhere));
}
