## `install_ops.rs`

E13 in the daemon (Milestone 6): installing the hook entries into Claude Code's
`settings.json` and the `notchling-*` skills into Claude Code's, Codex's and Antigravity's
skills folders. Built and switched off, like `acting`: the `install` switch is off at every
start, and until the maintainer turns it on the Swift app owns both (decision 0011).

| Op | Tier | Args | Reply |
| --- | --- | --- | --- |
| `install.plan` | agent, read | `{action?: "install" \| "remove", what?, with_swift_hooks?, node?}` | the envelope, `applied: false`; reads only, works with the switch off |
| `install.apply` | app | `{what?, with_swift_hooks?, node?, consentId?, parts?: {id: hash}}` | the envelope; `parts` is the hash each kept part had when the card was shown |
| `install.remove` | app | `{what?}` | the envelope |

`what` names the parts to act on; left out it is all of them. The names are `prompt_hooks`
(`PreToolUse` `AskUserQuestion` and `PermissionRequest` `*`, and the fence hook: `PreToolUse` `*` with the command
`notchling hook --fence`, timeout 30 s, which stops a cluster session's tool calls on a machine it moved away from;
it installs on every Mac, and outside a cluster it always passes), `page_hooks` (`PreToolUse`,
`PostToolUse` and `PostToolUseFailure` matching `Artifact`) and the skills' folder names
(`notchling-delegate`, `notchling-pages`, `notchling-settings` (Claude Code and Codex), and `notchling-vault` once the vault supplies it).

`node` (a node id) runs the call on that machine instead, with its own folders and its own `install` switch. Only the
primary forwards it, for the app tier, to an Active member; a `node` that is not a well-formed id is a bad request, never
a local run, and the node's own id runs locally. A node whose switch is off answers `applied: false`, `on: false` and
writes nothing. `install.remove` has no `node`.

Settings > Skills & Models lists the skills with `install.plan`. Reinstall Skills passes the
skill names in `what`. An individual Update passes the selected skill's `parts` and
`expectAfter` hashes. These calls leave the hooks alone and require the Install switch.
Show Changes sends `skillDiff: "<skill part id>"` to `install.plan` from the app tier.
A skill's `action` reads as `unchanged` (installed), `update` (out of date), `write`
(not installed) or `skip` (tool missing or folder left alone).

After the Install switch first comes on for a new build, the daemon updates installed
skills and hook entries whose fingerprints match. The `skillsAutoUpdate` setting controls
this behavior and defaults to true. After a startup check, `install.plan` and
`notchling install plan --json` can include an `autoUpdated` array in the reply. Each
entry is either `{kind: "skill", tool, name}` or `{kind: "hook", slot}`. The array
is empty if the check rewrote nothing. The report lasts for the daemon run.

The envelope:

```json
{"on": false, "applied": false,
 "message": "install is off: the Swift app owns hooks and skills until the maintainer turns this on",
 "backup": "/…/settings.json.notchling-backup-1794150245123",
 "plan": {"action": "install", "changed": true, "blocked": null,
   "hooks": {"file": "/…/settings.json", "state": "present", "read_only": false,
     "refused": null, "changed": true,
     "changes": ["add PreToolUse (AskUserQuestion): '/…/notchling' hook (timeout 300 s)"],
     "notes": ["the Swift app's hook is in PermissionRequest (*); it was not changed"],
     "present": [{"event": "PermissionRequest", "matcher": "*", "origin": "swift",
                  "command": "'/…/Notchling' --hook", "managed": false}]},
   "skills": [{"name": "notchling-pages", "tool": "claude", "path": "/…/skills/notchling-pages",
               "action": "write", "reason": null, "tool_missing": false, "error": null}]}}
```

- `message` is there while the switch is off (and `applied` is false, and nothing was written).
- `state` is `missing`, `empty`, `present`, or `refused` (with `refused` saying why: broken
  JSON, not an object, a dangling link, …). Planning a refused file is not an error.
- `blocked` is the reason an `install.apply` would be refused: the Swift app's `--hook` is
  still in the file, and two hooks must not both answer. `with_swift_hooks: true` goes ahead.
  Retirement rewrites the Swift entries (decision 0011), not this.
- `present` lists every `notchling hook` and Swift `--hook` entry in the file; `managed` is
  true for the ones in our places. Other hooks are never listed or changed.
- A failure (a refused file, a file that changed meanwhile, a write error) is code `failed`
  with a message; the file is then as it was. Nothing from the file reaches a message.
