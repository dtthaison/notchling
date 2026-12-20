---
kind: feature
---
Codex sessions can use Chrome. Turn on "Codex Uses Chrome" in Settings > Agents > Codex, or run `notchling settings set codexUseChrome true` (you confirm it on a card, like Claude's Use Chrome), and each Codex turn Notchling starts comes with a Chrome DevTools server it can drive. Nothing is written to `~/.codex/config.toml`. `notchling chrome status --json` lists each tool, whether Chrome is on for it and how it works; Antigravity is reported as not supported.
