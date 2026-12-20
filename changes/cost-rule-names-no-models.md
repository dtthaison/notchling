---
kind: fix
---
The cost rule file `~/.claude/rules/notchling-cost.md` no longer names any model, so it can't go stale when you change role picks. Each role row says to run `notchling delegate-models --for <role>`, which reads the live picks, headroom and Settings > Delegation. The file keeps only the work habits, and the delegation order is now one of them: change it with `notchling cost profile set --delegation-order agy,codex` (or `default`). An old file that nobody edited reads Out of Date; one you edited reads "Edited outside Notchling" in Settings > Models & Costs > Check, with Update (backs up the file, keeps your extra lines, rewrites it) and Keep. `notchling cost profile status [--json]` reports the same state.
