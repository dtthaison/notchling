---
kind: fix
---

Codex account lanes now clean up shared symlinks after the last turn and before delegated runs, create the shared sessions folder before linking and report accurately when sessions are not shared, release abandoned leases during cleanup sweeps, confirm the live login matches before reusing the shared home, bound lock waits without losing renewed logins, report when cleanup is left for a sweep, exclude running lane processes from switch checks, and store session-to-account records safely in `notchling.db`. (Part of #719)
