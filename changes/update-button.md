---
kind: feature
---
Notchling downloads a new release in the background, checks it against the release's SHA256SUMS and manifest.json, and offers an Update button that swaps the app, relaunches it and puts the old one back if the new one doesn't start. A new setting, Download Updates Automatically, is on by default; agents use `notchling update status|check|download|install`, and an install asks on an Inbox card first.
