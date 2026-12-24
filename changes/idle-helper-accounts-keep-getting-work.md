---
kind: fix
---

A Claude account in a lane whose login ran out while nothing was using it keeps getting delegated work, because the next job renews the login. A limit window whose reset time has passed now counts as empty, and Settings > Accounts says since when the limits haven't been read instead of asking you to sign in. (Fixes #656)
