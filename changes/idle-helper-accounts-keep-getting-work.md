---
kind: fix
---

A Claude account in a lane whose login ran out while nothing was using it keeps getting delegated work, because Claude Code renews the login the next time it runs. An account whose renewal failed, or whose last job was asked to sign in, is not picked for delegated work for an hour, or until its limits are read or a job with it succeeds. A limit window whose reset time has passed now counts as empty, and Settings > Accounts says since when the limits haven't been read instead of asking you to sign in. (Fixes #656)
