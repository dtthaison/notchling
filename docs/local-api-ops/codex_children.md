## `codex_children.rs`

The Codex child index: which rollouts are subagents of which thread. The daemon keeps `<data>/daemon/codex-children.db` (SQLite, one row per rollout: path, size, mtime, thread, parent, depth, nickname, role, start time) from a backfill of the newest 30 day folders and `platform::watch` on `<codex>/sessions`; a rollout whose size and time are unchanged is never read again, and a day's rows for files that are gone are swept when the day is read again. Deleting the file costs one backfill.

| Op | Tier | Args | Reply |
| --- | --- | --- | --- |
| `codex.children` | app (quiet) | `{thread}` | `{children: [{path, thread, parent, depth, nickname, role, started}]}`, oldest first; an unknown or empty `thread`, or the index not open yet, answers `{children: []}` |

Read only, no switch. With no daemon (a fixture root, a `--render`) the app reads the parent's day folder and the next one itself.
