---
kind: feature
---

Notchling Agent's Auto mode now keeps a record of what its reviewer decided. Each call, verdict, reason and reviewer model goes to the session's log. The Details Panel shows how many calls were allowed, asked or refused, with the latest ones listed. Audit has a new "Auto Mode Decisions" event kind, and `notchling agent --json` reports `agent.mode` and, in Auto mode, the counts. (Part of #511)
