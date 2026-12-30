---
kind: fix
---

When Notchling picks an account for a delegated job, it now takes the one whose week resets first, so room that is about to expire gets used. An account close to its 5-hour limit is passed over until that resets, and the job's reason says when the week resets if that decided it. For Claude, the account your main chat uses is taken only when no other has room; as before, a job isn't given to the account that asks while another can take it, and `delegate-models` now prints `--account auto` so the account is chosen when the job starts. A Codex or Antigravity job with no account named still stays on the login in use while it has room.
