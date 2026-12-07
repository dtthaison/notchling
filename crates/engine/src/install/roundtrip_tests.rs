use super::command::{classify, Origin};
use super::file::{apply, BACKUP_SUFFIX};
use super::testutil::*;
use serde_json::Value;
use std::fs;

const MCP_AND_MORE: &str = r#"{
  "$schema": "https://json.schemastore.org/claude-code-settings.json",
  "mcpServers": {
    "shardx": { "command": "ssh", "args": ["root@vps", "shardx-mcp"], "env": { "TOKEN": "test-not-real" } },
    "docs": { "type": "http", "url": "https://example.invalid/mcp" }
  },
  "enabledMcpjsonServers": ["memory", "github"],
  "permissions": { "allow": ["mcp__shardx__*", "Bash(ls:*)"], "deny": [] },
  "hooks": {
    "PreToolUse": [
      { "matcher": "*", "hooks": [{ "type": "command", "command": "~/bin/audit-all.sh", "timeout": 3 }] },
      { "matcher": "Artifact", "hooks": [{ "type": "command", "command": "~/bin/artifact-watch.sh" }] }
    ],
    "PermissionRequest": [
      { "matcher": "*", "hooks": [{ "type": "command", "command": "~/bin/ask-me.sh", "timeout": 300 }] }
    ],
    "PostToolUse": [
      { "matcher": "Artifact", "hooks": [{ "type": "command", "command": "~/bin/after-artifact.sh" }] }
    ],
    "SessionStart": [
      { "hooks": [{ "type": "command", "command": "~/bin/start.sh" }] }
    ]
  },
  "statusLine": { "type": "command", "command": "~/.claude/statusline.sh" },
  "apiKeyHelper": "~/bin/key-helper.sh",
  "autoUpdates": false,
  "unicode": "café / 日本語 é"
}
"#;

const FILES: [(&str, &str); 9] = [
    ("mcp", MCP_AND_MORE),
    ("user", USER_HOOKS),
    ("none", NO_HOOKS),
    ("empty-hooks", EMPTY_HOOKS),
    ("swift", SWIFT_INSTALLED),
    ("odd", ODD),
    ("compact", COMPACT),
    ("unknown", UNKNOWN_KEYS),
    (
        "braces",
        "{\"a\":\"} {\",\"mcpServers\":{\"x\":{\"command\":\"y\"}}}",
    ),
];

fn without_ours(mut v: Value) -> Value {
    if let Some(hooks) = v.get_mut("hooks").and_then(Value::as_object_mut) {
        let events: Vec<String> = hooks.keys().cloned().collect();
        for event in events {
            let Some(groups) = hooks.get_mut(&event).and_then(Value::as_array_mut) else {
                continue;
            };
            for group in groups.iter_mut() {
                if let Some(list) = group.get_mut("hooks").and_then(Value::as_array_mut) {
                    list.retain(|h| {
                        let c = h.get("command").and_then(Value::as_str).unwrap_or("");
                        classify(c) != Some(Origin::Notchling)
                    });
                }
            }
            groups.retain(|g| {
                g.get("hooks")
                    .and_then(Value::as_array)
                    .is_none_or(|l| !l.is_empty())
            });
            if groups.is_empty() {
                hooks.remove(&event);
            }
        }
        if hooks.is_empty() {
            v.as_object_mut().map(|o| o.remove("hooks"));
        }
    }
    v
}

fn backups(dir: &Scratch) -> Vec<String> {
    dir.names()
        .into_iter()
        .filter(|n| n.contains(BACKUP_SUFFIX))
        .collect()
}

#[test]
fn install_then_uninstall_leaves_every_other_key_and_hook_as_it_was() {
    for (name, original) in FILES {
        let dir = Scratch::new("roundtrip");
        let path = dir.path("settings.json");
        fs::write(&path, original).unwrap();

        let installed = apply(&path, &install_all(), 1_000).unwrap();
        assert!(installed.wrote, "{name}");
        let after_install = fs::read_to_string(&path).unwrap();
        assert_ne!(after_install, original, "{name}");
        assert_eq!(
            without_ours(value(&after_install)),
            without_ours(value(original)),
            "{name}: install changed something that is not ours"
        );
        let ours = value(&after_install)["hooks"]["PermissionRequest"]
            .as_array()
            .map(|g| {
                g.iter()
                    .flat_map(|g| g["hooks"].as_array().cloned().unwrap_or_default())
                    .filter(|h| {
                        classify(h["command"].as_str().unwrap_or("")) == Some(Origin::Notchling)
                    })
                    .count()
            })
            .unwrap_or(0);
        assert_eq!(ours, 1, "{name}: our hook is installed");

        let first_backup = dir.path(&format!("settings.json{BACKUP_SUFFIX}-1000"));
        assert_eq!(
            fs::read_to_string(&first_backup).unwrap(),
            original,
            "{name}: the backup is the file as it was"
        );

        let removed = apply(&path, &remove_all(), 2_000).unwrap();
        assert!(removed.wrote, "{name}");
        let after_remove = fs::read_to_string(&path).unwrap();
        assert_eq!(
            fs::read_to_string(dir.path(&format!("settings.json{BACKUP_SUFFIX}-2000"))).unwrap(),
            after_install,
            "{name}"
        );
        assert_eq!(
            without_ours(value(&after_remove)),
            without_ours(value(original)),
            "{name}: uninstall changed something that is not ours"
        );
        if !matches!(name, "odd" | "empty-hooks") {
            assert_eq!(after_remove, original, "{name}: not byte for byte");
        }
        assert_eq!(backups(&dir).len(), 2, "{name}");
    }
}

#[test]
fn a_user_mcp_server_and_hook_survive_with_their_text_untouched() {
    let dir = Scratch::new("roundtrip-mcp");
    let path = dir.path("settings.json");
    fs::write(&path, MCP_AND_MORE).unwrap();
    apply(&path, &install_all(), 5).unwrap();
    let installed = fs::read_to_string(&path).unwrap();
    for kept in [
        r#""mcpServers": {
    "shardx": { "command": "ssh", "args": ["root@vps", "shardx-mcp"], "env": { "TOKEN": "test-not-real" } },
    "docs": { "type": "http", "url": "https://example.invalid/mcp" }
  }"#,
        r#"{ "matcher": "*", "hooks": [{ "type": "command", "command": "~/bin/audit-all.sh", "timeout": 3 }] }"#,
        r#""unicode": "café / 日本語 é""#,
        r#""apiKeyHelper": "~/bin/key-helper.sh""#,
    ] {
        assert!(installed.contains(kept), "{kept}");
    }
    let again = apply(&path, &install_all(), 6).unwrap();
    assert!(!again.wrote && again.backup.is_none());
}

#[test]
fn nothing_but_the_given_folder_is_touched() {
    let dir = Scratch::new("roundtrip-root");
    let path = dir.path("settings.json");
    fs::write(&path, MCP_AND_MORE).unwrap();
    apply(&path, &install_all(), 7).unwrap();
    apply(&path, &remove_all(), 8).unwrap();
    let mut names = dir.names();
    names.sort();
    assert_eq!(
        names,
        vec![
            "settings.json".to_string(),
            format!("settings.json{BACKUP_SUFFIX}-7"),
            format!("settings.json{BACKUP_SUFFIX}-8"),
        ]
    );
}
